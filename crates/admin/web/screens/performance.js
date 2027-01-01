// Performance. Its routes are in src/screens/performance.rs.
import { card, el, put, row, segments, select, table, when } from "../lib.js";
import { chart } from "../chart.js";

const SPANS = [[1, "1 hour"], [24, "24 hours"], [168, "7 days"]];
const GB = 2 ** 30;
const MEGABIT = 125_000;
// How long a step may take for 60 of them to be done in a second.
const STEP_MS = 1000 / 60;

const few = (n) => String(Number(n.toFixed(n >= 100 ? 0 : n >= 10 ? 1 : 2)));
const percent = (share) => `${Math.round(share * 100)}%`;
const size = (bytes) => (bytes >= GB ? `${few(bytes / GB)} GB` : `${Math.round(bytes / 2 ** 20)} MB`);
const megabits = (n) => `${few(n / MEGABIT)} Mb/s`;
const given = (value, words) => (value === null || value === undefined ? "–" : words(value));

export default {
  title: "Performance",
  under: "Every machine and game server in this game",
  show(root, page) {
    let hours = 24;
    let of = "machines";
    let totals = [];
    const slots = new Map();

    const pick = el("select", { id: "of", "aria-label": "What the charts show" });
    const note = el("p", { class: "note", hidden: true });
    const fault = el("p", { class: "fault", role: "alert", hidden: true });
    const memoryNote = el("span", { class: "note" }, "GB");
    const stepNote = el("span", { class: "note" });
    const rateNote = el("span", { class: "note" });
    const scaled = (by) => (v) => few(v / by);
    const charts = {
      processor: chart({ words: percent, axis: percent, fixed: [0, 0.25, 0.5, 0.75, 1] }),
      memory: chart({ words: (v) => `${few(v)} GB`, axis: few }),
      sent: chart({ words: (v) => `${few(v)} Mb/s`, axis: few }),
      received: chart({ words: (v) => `${few(v)} Mb/s`, axis: few }),
      slowest: chart({ words: (v) => `${few(v)} ms`, axis: few, limit: { at: STEP_MS, words: "16.7 ms: slower than this and the game lags" } }),
      steps: chart({ words: (v) => `${few(v)} a second`, axis: few, fixed: [0, 15, 30, 45, 60] }),
    };
    const now = table([
      { name: el("span", { class: "unseen" }, "Name"), width: 18 }, { name: "CPU", width: 10, right: true }, { name: "Memory", width: 14, right: true },
      { name: "Network in", width: 13, right: true }, { name: "Network out", width: 13, right: true }, { name: "Slowest step", width: 12, right: true },
      { name: "Steps a second", width: 10, right: true }, { name: "Disk free", width: 9, right: true },
    ], { least: 760, most: 50, none: "Nothing has told of itself yet." });

    /** A colour for each line, which it keeps while it is shown. */
    const coloured = (lines) => {
      const shown = new Set(lines.map((line) => line.id));
      for (const id of slots.keys()) if (!shown.has(id)) slots.delete(id);
      for (const line of lines) {
        if (!slots.has(line.id)) slots.set(line.id, [0, 1, 2, 3].find((n) => ![...slots.values()].includes(n)));
      }
      return lines.map((line) => ({ ...line, slot: slots.get(line.id) }));
    };

    const offer = (given) => {
      // A list that is open is not changed under the hand.
      if (document.activeElement === pick && pick.options.length) return;
      const named = ([id, name, started]) => el("option", { value: String(id) }, started ? `${name}, started ${when(started)}` : name);
      put(pick, el("option", { value: "machines" }, "By machine"), el("option", { value: "servers" }, "By game server"),
        given.machines.length > 1 && el("optgroup", { label: "One machine" }, given.machines.map(named)),
        given.servers.length > 0 && el("optgroup", { label: "One game server" }, given.servers.map(named)));
      pick.value = of;
    };

    const draw = (given) => {
      fault.hidden = true;
      offer(given);
      const lines = coloured(given.lines);
      const over = { from: given.from, step: given.step };
      const series = (figure, by = 1) => ({
        ...over,
        lines: lines.map(({ name, slot, values }) => ({ name, slot, values: values[figure].map((v) => (v === null ? null : v / by)) })),
      });
      const game = (figure) => ({ ...over, lines: [{ name: "All game servers", values: given.game[figure] }] });
      charts.processor.draw(series("processor"));
      charts.memory.draw(series("memory", GB));
      charts.sent.draw(series("sent", MEGABIT));
      charts.received.draw(series("received", MEGABIT));
      const servers = lines.length > 0 && lines.every((line) => line.server);
      for (const figure of ["slowest", "steps"]) charts[figure].draw(servers ? series(figure) : game(figure));
      put(stepNote, servers ? "Milliseconds" : "Milliseconds, over all game servers");
      put(rateNote, servers ? "60 is full speed" : "Of the slowest game server; 60 is full speed");
      const each = new Set(totals);
      put(memoryNote, !servers && each.size === 1 ? `GB, of ${few([...each][0] / GB)}${totals.length > 1 ? " on each" : ""}` : "GB");
      note.hidden = !given.left_out;
      put(note, `The 4 that used the processor most are drawn, and ${given.left_out} more are not. Choose one to see it alone.`);
    };
    const failed = (error) => {
      if (error.status === 401) return;
      put(fault, error.message);
      fault.hidden = false;
    };

    root.append(
      el("div", { class: "finder level" }, segments("How far back", SPANS, hours, (value) => {
        hours = value;
        stop.now();
      }), pick), note, fault,
      row(card("CPU", el("span", { class: "note" }, "Share of the whole machine"), charts.processor), card("Memory", memoryNote, charts.memory)),
      row(card("Network out", el("span", { class: "note" }, "Megabits a second"), charts.sent), card("Slowest step", stepNote, charts.slowest)),
      row(card("Network in", el("span", { class: "note" }, "Megabits a second"), charts.received), card("Steps a second", rateNote, charts.steps)),
      card("Now", null, now));
    pick.addEventListener("change", () => {
      of = pick.value;
      stop.now();
    });

    page.watch("performance", ({ lines }) => {
      totals = lines.map((line) => line.memory_total).filter(Boolean);
      now.fill(lines.map((line) => [
        line.server === null ? line.name : el("span", { class: "under" }, line.name),
        given(line.now.processor, percent), given(line.now.memory, size), given(line.now.received, megabits), given(line.now.sent, megabits),
        given(line.now.slowest, (ms) => `${few(ms)} ms`), given(line.now.steps, (n) => String(Math.round(n))), given(line.disk_free, size),
      ]));
    });
    // What is asked for may have changed while it was on its way.
    const asked = () => `performance/charts?hours=${hours}&of=${of}`;
    let path = null;
    const stop = page.watch(() => (path = asked()), (given) => {
      if (path !== asked()) return stop.now();
      draw(given);
    }, failed, 15_000);
  },
};
