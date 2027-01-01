// Game servers. Its routes are in src/screens/servers.rs.
import { brief, button, bytes, card, chip, dialog, el, facts, field, linked, plural, put, select, send, set, table, toast } from "../lib.js";

const MOST_NAMES = 12;

/** Which way most of a machine's last players came. */
function came(m) {
  if (!m.came?.of) return "Nobody yet";
  const { of, websocket } = m.came;
  const most = websocket * 2 > of;
  return el("span", {}, chip(most ? "WebSocket" : "QUIC", most ? "warn" : "good"), ` ${most ? websocket : of - websocket} of ${of}`);
}

async function start(places, done) {
  const which = select(places.map((p) => [p.id, p.name]), places[0].id);
  let started = null;
  const did = await dialog({
    title: "Start a server",
    words: "It waits for players, who are sent to it as the others fill. One that empties stops as the game's servers always do.",
    inside: places.length > 1 ? [field("Place", which)] : [],
    action: "Start",
  }, async () => {
    started = await send("servers/start", { place: Number(which.value) });
  });
  if (did) {
    toast(`Game server ${started.server} is running.`);
    done(started.server);
  }
}

const playing = (n) => (n === 0 ? "Nobody is playing on it." : n === 1 ? "1 player is playing on it." : `${n} players are playing on it.`);

async function drain(s, again) {
  const did = await dialog({
    title: `Drain ${s.id} ${s.place}?`,
    words: `${playing(s.players.length)} They play on, nobody else is let in, and it stops once it is empty. This cannot be taken back.`,
    action: "Drain",
  }, () => send("servers/drain", { server: s.id }));
  if (did) toast(s.players.length ? `Game server ${s.id} takes no more players.` : `Game server ${s.id} was empty, so it stops.`);
  again();
}

async function halt(s, again) {
  const words = el("input", { maxlength: 250, autocomplete: "off", placeholder: "The server is shutting down" });
  const did = await dialog({
    title: `Stop ${s.id} ${s.place}?`,
    words: `${playing(s.players.length)} ${s.players.length ? "They are disconnected at once, and what they saved is kept." : ""}`,
    inside: [field("What they are told", words, "They read it as they are disconnected.")],
    action: "Stop the server",
    kind: "danger",
  }, () => send("servers/stop", { server: s.id, message: words.value }));
  if (did) toast(`Game server ${s.id} is stopping.`);
  again();
}

/** One server, drawn once; `fill` gives it how it is now. */
function one(again) {
  let now = null;
  const title = el("h2");
  const list = facts();
  const who = el("div");
  const drains = button("Drain", () => drain(now, again));
  const stops = button("Stop now", () => halt(now, again), "quiet-danger");
  const made = el("section", { class: "card", id: "server" },
    title, list,
    el("div", {}, el("b", {}, "Players here"), who),
    el("div", { class: "actions" }, linked("Players", "players"), linked("Log", "log")),
    el("div", { class: "more" }, el("div", { class: "actions" }, drains, stops),
      el("span", { class: "note" }, "Draining lets no new players in, and stops the server once it is empty.")));
  let names = "";
  made.fill = (s) => {
    now = s;
    set(title, `${s.id} ${s.place}`);
    list.fill([
      ["State", s.state],
      ["Place", s.reserved ? `${s.place}, reserved for a teleport` : s.place],
      ["Machine", s.machine],
      ["UDP port", s.port],
      ["Up for", brief(s.up)],
      ["Steps a second", s.steps],
      ["Slowest step", s.slowest === null ? null : `${s.slowest} ms`],
      ["Memory", s.memory && bytes(s.memory)],
      ["Job id", s.job],
    ]);
    const told = JSON.stringify(s.players);
    if (told !== names) {
      const links = s.players.slice(0, MOST_NAMES).flatMap((p, i) => [i ? ", " : null, el("a", { href: `#players/${p.id}` }, p.name || `User ${p.id}`)]);
      const more = s.players.length - MOST_NAMES;
      put(who, s.players.length ? [links, more > 0 && ` and ${more} more`] : el("span", { class: "soft" }, "Nobody"));
    }
    names = told;
    const runs = s.state === "Running" || s.state === "Not answering";
    drains.hidden = !runs;
    stops.hidden = !(runs || s.state === "Draining");
  };
  return made;
}

export default {
  title: "Game servers",
  under: "",
  show(root, page) {
    let chosen = Number(page.at) || null;
    let now = null;
    const again = () => stop.now();
    const begin = button("Start a server", () => start(now.places, choose), "primary");
    begin.disabled = true;
    page.head.append(begin);
    const running = table(
      [{ name: "Server", width: 24 }, { name: "Machine", width: 17 }, { name: "State", width: 19 }, { name: "Players", width: 15 }, { name: "Steps a second", width: 14, right: true }, { name: "Up for", width: 11, right: true }],
      { least: 620, most: 25, none: "No game server is running. One starts when a player joins." });
    const machines = table(
      [{ name: "Machine", width: 20 }, { name: "Servers", width: 14 }, { name: "UDP ports", width: 22 }, { name: "Players come by", width: 28 }, { name: "Last heard", width: 16 }],
      { least: 560, most: 25, none: "No machine has joined. Start the agent on each that is to run game servers." });
    const advice = el("div");
    const about = el("span", { class: "note" });
    const detail = one(again);
    const list = el("div", {}, card("Running", null, running), card("Machines", about, machines, advice));
    const both = el("div", { class: "beside-it" }, list, detail);
    // Each server's button is kept, so that it is not drawn anew under a finger.
    const opens = new Map();
    const choose = (id, seen = false) => {
      chosen = id;
      page.goes(String(id));
      if (now) draw();
      if (!seen) return again();
      // On a phone it is under the list.
      if (detail.getBoundingClientRect().top > innerHeight - 80) detail.scrollIntoView({ behavior: "smooth" });
    };
    const opener = (s) => {
      if (!opens.has(s.id)) opens.set(s.id, el("button", { type: "button", class: "opens", click: () => choose(s.id, true) }, `${s.id} ${s.place}`));
      return opens.get(s.id);
    };
    const draw = () => {
      const s = now.servers.find((s) => s.id === chosen) ?? now.servers[0];
      for (const id of opens.keys()) if (!now.servers.some((s) => s.id === id)) opens.delete(id);
      detail.hidden = !s;
      if (s) detail.fill(s);
      running.fill(now.servers.map((each) => Object.assign([
        opener(each), each.machine, each.mark === "good" ? each.state : chip(each.state, each.mark),
        `${each.players.length} of ${each.most}`, each.steps ?? "–", brief(each.up),
      ], { chosen: each === s })));
    };
    const stop = page.watch("servers", (given) => {
      now = given;
      begin.disabled = false;
      if (!both.isConnected) root.append(both);
      const count = now.servers.length;
      page.under(`${count} running${now.room === null ? "" : `, room for ${now.room}`}. A new one starts by itself when the others are full.`);
      draw();
      set(about, now.agents ? "Each runs an agent joined to this coordinator" : "");
      machines.fill(now.machines.map((m) => [
        m.name, m.most === null ? String(m.servers) : `${m.servers} of ${m.most}`, m.ports ?? "Any that is free", came(m),
        m.heard === null ? "Now" : m.heard < 60 ? `${m.heard} s ago` : `${Math.floor(m.heard / 60)} min ago`,
      ]));
      const warned = now.machines.filter((m) => m.advice);
      put(advice, warned.map((m) => el("div", { class: "tell" }, el("div", {}, el("strong", {}, `${m.name}:`), ` ${m.advice} Players there can play, but less smoothly.`))));
    });
  },
};
