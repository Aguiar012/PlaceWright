// Log. Its route is in src/screens/log.rs.
import { asking, button, chip, el, put, read, Refused, segments, typed } from "../lib.js";

const LEVELS = [["all", "All"], ["error", "Errors"], ["warning", "Warnings"], ["scripts", "Scripts"]];
const CHIPS = { error: ["Error", "bad"], warning: ["Warning", "warn"], info: ["Info", ""] };
// How many are wanted at a time, and the most that are shown before the oldest give way.
const PAGE = 100;
const MOST = 1000;

const clock = new Intl.DateTimeFormat("en-GB", { hour: "2-digit", minute: "2-digit", second: "2-digit" });
const date = new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "short" });

function time(ms) {
  const at = new Date(ms);
  const today = at.toDateString() === new Date().toDateString();
  return el("time", { class: "mono", datetime: at.toISOString() }, today ? clock.format(at) : `${date.format(at)} ${clock.format(at)}`);
}

/** Who wrote it: `server 12` as `Server 12`, `machine fra-1` as `fra-1`. */
function named(writer) {
  const word = writer.replace(/^machine /, "");
  return word === writer ? word[0].toUpperCase() + word.slice(1) : word;
}

export default {
  title: "Log",
  under: "Everything the coordinator, the machines and the scripts write",
  show(root, page) {
    let level = "all";
    let paused = false;
    // The place where the log ended when it was last read, and where the lines shown end.
    let end = null;
    let older = null;
    let most = MOST;
    let known = "";
    let turn = 0;

    const writer = el("select", { id: "writer", "aria-label": "Written by" }, el("option", { value: "" }, "Everything"));
    const find = typed(el("input", { id: "find", type: "search", "aria-label": "Search", placeholder: "Search", autocapitalize: "none", autocomplete: "off", spellcheck: "false", maxlength: 200 }), () => begin());
    const body = el("tbody");
    const column = (name, width) => {
      const made = el("th", { scope: "col" }, name);
      made.style.width = `${width}%`;
      return made;
    };
    const lines = el("table", { class: "log", hidden: true }, el("thead", {}, el("tr", {}, column("Time", 11), column("Level", 11), column("Written by", 14), column("Message", 64))), body);
    const note = el("p", { class: "soft log-note", role: "status" }, "Looking…");
    const fault = el("p", { class: "fault", role: "alert", hidden: true });
    const more = button("Show older", () => {
      most += PAGE;
      return look(turn);
    });
    more.hidden = true;
    const pause = button("Pause", () => {
      paused = !paused;
      put(pause, paused ? "Continue" : "Pause");
      pause.setAttribute("aria-pressed", String(paused));
      tell();
      if (!paused) live.now();
    });

    const fields = () => ({
      level: level === "error" || level === "warning" ? level : null,
      scripts: level === "scripts" ? true : null,
      writer: writer.value || null,
      words: find.value.trim() || null,
    });
    const line = (one) => {
      const [words, kind] = one.level === "info" && one.script !== null ? ["Print", "print"] : CHIPS[one.level];
      const made = el("tr", {}, el("th", { scope: "row" }, time(one.ms)), el("td", {}, chip(words, kind)), el("td", {}, named(one.writer)), el("td", { class: "mono" }, one.text));
      made.at = one.at;
      return made;
    };
    const tell = (looking = false) => {
      lines.hidden = !body.rows.length;
      more.hidden = looking || older === null;
      if (looking) put(note, "Looking further back…");
      else if (paused) put(note, "Paused. New lines wait.");
      else put(note, body.rows.length ? "New lines appear at the top." : "Nothing of that is in the log yet. New lines appear here.");
    };
    const failed = (error) => {
      if (error.status === 401) return;
      if (!(error instanceof Refused)) console.error(error);
      put(fault, error.message);
      fault.hidden = false;
      if (!body.rows.length) put(note, "");
    };
    // What each answer tells besides its lines.
    const took = (given) => {
      end = given.end ?? end;
      put(fault, given.fault && `The log cannot be written, so what happens now is not in it: ${given.fault}`);
      fault.hidden = !given.fault;
      const writers = [...new Set([...given.writers, writer.value].filter(Boolean))];
      if (writers.join("\n") === known || document.activeElement === writer) return;
      known = writers.join("\n");
      const now = writer.value;
      put(writer, el("option", { value: "" }, "Everything"), writers.map((one) => el("option", { value: one }, named(one))));
      writer.value = now;
    };

    /** Looks back from where the lines shown end, until there are enough more. */
    const look = async (mine) => {
      let wanted = PAGE;
      tell(true);
      try {
        do {
          const given = await read(asking("log", { ...fields(), before: older, most: wanted }));
          if (mine !== turn) return;
          if (end === null || older === null) took(given);
          body.append(...given.lines.map(line));
          older = given.older;
          wanted -= given.lines.length;
          tell(true);
        } while (older !== null && wanted > 0);
      } catch (error) {
        if (mine !== turn) return;
        failed(error);
      }
      tell();
    };
    /** Starts from the newest line, with what is asked for now. */
    const begin = () => {
      const mine = ++turn;
      [end, older, most] = [null, null, MOST];
      put(body);
      return look(mine);
    };

    page.head.append(pause);
    writer.addEventListener("change", () => begin());
    root.append(
      el("div", { class: "finder level" }, segments("Which lines", LEVELS, level, (value) => {
        level = value;
        begin();
      }), writer, find),
      fault, el("section", { class: "card" }, el("div", { class: "scroll" }, lines), note, more));
    begin();

    // The lines since the log was last read. While there is nothing to go on from, or it is
    // paused, only how the log does is asked for.
    let mine = turn;
    const since = () => {
      mine = turn;
      return asking("log", paused || end === null ? { most: 1 } : { ...fields(), after: end, most: 500 });
    };
    const live = page.watch(since, (given) => {
      if (paused || mine !== turn || end === null) return;
      // More came than one answer holds: start again from the newest.
      if (given.older !== null) return begin();
      took(given);
      body.prepend(...given.lines.map(line));
      if (body.rows.length > most) {
        while (body.rows.length > most) body.lastChild.remove();
        older = body.lastChild.at;
      }
      if (given.lines.length) tell(!more.hidden ? false : older !== null);
    }, failed);
  },
};
