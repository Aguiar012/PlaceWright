// Overview. Its routes are in src/screens/overview.rs.
import { button, bytes, brief, card, dialog, el, field, linked, midnight, number, plural, put, row, send, table, toast, when } from "../lib.js";
import { chart } from "../chart.js";
import { restartButton } from "../restart.js";

/** The most who played at once over the last 24 hours, and when that was last so. */
function peakOf({ from, step, values }) {
  const most = Math.max(...values.filter((value) => value !== null));
  return most > 0 ? `Most at once: ${number(most)}, ${when(from + values.lastIndexOf(most) * step).replace(/^(To|Yester)day/, (day) => day.toLowerCase())}` : "";
}

/** What was sold today, as the words under it and the amount; `null` where the coordinator does
 * not see it. */
function salesToday(sales) {
  return sales && [`${number(sales.orders)} ${sales.orders === 1 ? "order" : "orders"}`, sales.money || "0"];
}

function announce() {
  const words = el("textarea", { rows: 3, maxlength: 250, required: true, autofocus: true });
  let told = null;
  return dialog({
    title: "Announce to players",
    words: "Everyone who is playing reads it at once.",
    inside: [field("What they read", words, "250 characters at most.")],
    action: "Announce",
  }, async () => {
    told = await send("announce", { text: words.value });
  }).then((did) => {
    if (!did) return;
    if (told.failed) toast(`Not every game server showed it. ${told.failed}`, "bad");
    else toast(told.servers ? `Shown on ${plural(told.servers, "game server")}.` : "No game server is running, so nobody read it.");
  });
}

/** What is wrong, each with a way to more of it. */
const wrong = (one) => {
  const [screen, which] = one.go.split("/");
  const words = { log: "Open log", performance: "See performance", servers: which ? `See game server ${which}` : "See machines" }[screen];
  return el("div", { class: `tell ${one.mark}` }, el("div", {}, el("strong", {}, one.title), " ", one.words), linked(words, one.go));
};

const figure = (name, note, value) =>
  el("div", { class: "figure" }, el("div", {}, el("b", {}, name), note && el("span", { class: "note" }, note)), el("strong", {}, value));

function today(now) {
  const { players, servers, room, crashes, crashed } = now;
  const sales = salesToday(now.sales);
  return [
    players && figure("Players", `${number(players[1])} for the first time`, number(players[0])),
    figure("Game servers", room === null ? "running" : "ports in use", room === null ? number(servers) : `${servers} of ${room}`),
    figure("Server crashes", crashed && `Game server ${crashed[0]}, ${when(crashed[1]).replace("Today ", "")}`, number(crashes)),
    sales && figure("Sales", ...sales),
  ];
}

function level(name, share, words) {
  const filled = el("div");
  filled.style.width = `${Math.round(Math.min(share, 1) * 100)}%`;
  return el("div", {}, el("span", { class: "named" }, name), el("div", { class: `gauge ${share >= 0.9 ? "warn" : ""}` }, filled), el("span", { class: "amount" }, words));
}

/** So much of so much, with the unit once where both have it. */
const of = ([used, total]) => {
  const [some, all] = [bytes(used), bytes(total)];
  return some.slice(-2) === all.slice(-2) ? `${some.slice(0, -3)} of ${all}` : `${some} of ${all}`;
};

const machine = (m) => {
  const servers = m.servers ? plural(m.servers, "game server") : "no game servers";
  return el("div", { class: "machine" },
    el("div", {}, el("strong", {}, m.name), el("span", { class: "note" }, servers)),
    m.load ? [
      level("CPU", m.load.processor, `${Math.round(m.load.processor * 100)}%`),
      m.load.memory[1] > 0 && level("Memory", m.load.memory[0] / m.load.memory[1], of(m.load.memory)),
      m.load.disk[1] > 0 && level("Disk", m.load.disk[0] / m.load.disk[1], of(m.load.disk)),
    ] : el("span", { class: "note" }, "It has not said yet how busy it is."));
};

const event = (e) =>
  el("li", {}, el("time", {}, when(e.at).replace("Today ", "")), el("span", {}, e.bad && [el("strong", {}, e.bad), " "], e.words));

export default {
  title: "Overview",
  under: "How the game is doing right now",
  show(root, page) {
    const again = () => stop.now();
    page.head.append(button("Announce to players", () => announce().then(again)), restartButton(page));
    const wrongs = el("div", { class: "stack", role: "status", hidden: true });
    const peak = el("span", { class: "note" });
    const players = chart({ words: (n) => plural(n, "player"), axis: number, whole: true });
    const figures = el("div");
    const servers = table(
      [{ name: "Server", width: 28 }, { name: "Machine", width: 18 }, { name: "Players", width: 14 }, { name: "Steps a second", width: 14, right: true }, { name: "Memory", width: 12, right: true }, { name: "Up for", width: 14, right: true }],
      { least: 640, none: "No game server is running. One starts when a player joins." });
    const machines = el("div");
    const events = el("ul", { class: "events" });
    const first = row(card("Players over the last 24 hours", peak, players), card("Today", null, figures));
    first.firstChild.style.flex = "2.2 1 480px";
    first.lastChild.style.flex = "1 1 290px";
    const cards = [
      first,
      card("Game servers", el("a", { href: "#servers" }, "Manage"), servers),
      row(card("Machines", el("a", { href: "#performance" }, "Performance"), machines), card("Recent activity", el("a", { href: "#log" }, "Open log"), events)),
    ];
    let before = "";
    const stop = page.watch(() => `overview?from=${midnight()}`, (now) => {
      if (!first.isConnected) root.append(wrongs, ...cards);
      // Said again only when it is something else, as it is read out.
      const told = JSON.stringify(now.wrong);
      if (told !== before) put(wrongs, now.wrong.map(wrong));
      before = told;
      wrongs.hidden = !now.wrong.length;
      const { from, step, values } = now.chart;
      players.draw({ from, step, lines: [{ name: "Players", values }] });
      put(peak, peakOf(now.chart));
      put(figures, today(now.today));
      servers.fill(now.servers.map((s) => [
        el("a", { href: `#servers/${s.id}` }, `${s.id} ${s.place}`), s.machine, `${s.players.length} of ${s.most}`,
        s.steps ?? "–", s.memory ? bytes(s.memory) : "–", brief(s.up),
      ]));
      put(machines, now.machines.map(machine));
      put(events, now.events.length ? now.events.map(event) : el("li", {}, el("span", { class: "soft" }, "Nothing yet.")));
    });
  },
};
