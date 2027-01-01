// Players. Its routes are in src/screens/players.rs.
import { askPassword, brief, button, chip, dialog, el, facts, field, linked, midnight, number, put, read, segments, select, send, set, table, toast, typed, when } from "../lib.js";

const WAYS = { "guest-key": "Guest key", steam: "Steam", google: "Google", email: "Email" };
const ways = (all) => (all?.length ? all.map((way) => WAYS[way] ?? way).join(", ") : "–");
const named = (p) => p.name || `User ${p.id}`;
const day = new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "short", year: "numeric" });
const date = (ms) => (ms === null ? null : day.format(new Date(ms)));
const until = (ms) => (ms === null ? "For good" : `${date(ms)} ${new Date(ms).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" })}`);
const TERMS = [[1, "1 hour"], [24, "1 day"], [72, "3 days"], [168, "7 days"], [720, "30 days"], [8760, "1 year"], [0, "For good"]];

const LISTS = {
  now: {
    words: "Playing now",
    none: "Nobody to show.",
    columns: [{ name: "Player", width: 22 }, { name: "User id", width: 11 }, { name: "Where", width: 20 }, { name: "Logs in with", width: 15 }, { name: "In for", width: 12 }, { name: "Route", width: 12 }, { name: "Ping", width: 8, right: true }],
  },
  everyone: {
    words: "Everyone",
    none: "Nobody to show.",
    columns: [{ name: "Player", width: 28 }, { name: "User id", width: 14 }, { name: "Last seen", width: 22 }, { name: "Logs in with", width: 20 }, { name: "Time played", width: 16, right: true }],
  },
  banned: {
    words: "Banned",
    none: "Nobody to show.",
    columns: [{ name: "Player", width: 24 }, { name: "User id", width: 12 }, { name: "Ends", width: 24 }, { name: "What they are told", width: 40 }],
  },
  deleted: {
    words: "Deleted",
    none: "Nobody was deleted in the last weeks.",
    columns: [{ name: "Player", width: 20 }, { name: "User id", width: 12 }, { name: "Deleted", width: 22 }, { name: "What the game saved", width: 24 }, { name: "To look at", width: 22 }],
  },
};

async function kick(p, again) {
  const words = el("input", { maxlength: 250, autocomplete: "off", autofocus: true });
  const did = await dialog({
    title: `Kick ${named(p)}?`,
    words: "They are disconnected at once, and may join again. To keep them out, ban them.",
    inside: [field("What they are told", words)],
    action: "Kick player",
    kind: "danger",
  }, () => send("players/kick", { user: p.id, message: words.value }));
  if (did) toast(`${named(p)} was disconnected.`);
  again();
}

async function ban(p, again) {
  const term = select(TERMS, 24);
  const told = el("input", { maxlength: 400, autocomplete: "off", value: p.ban?.told });
  const note = el("input", { maxlength: 1000, autocomplete: "off", placeholder: "Only admins see this", value: p.ban?.note });
  const address = el("input", { type: "checkbox", disabled: !p.address });
  const words = p.address
    ? `Block their address too, ${p.address}. A guest can otherwise come back with a new guest key. It shuts out everyone behind the same address, and lasts 30 days at most. Where a proxy hides the addresses of players, that is everyone.`
    : "Their address is not known, so it cannot be blocked too.";
  let done = null;
  const did = await dialog({
    title: `Ban ${named(p)}?`,
    inside: [field("For how long", term), field("What they are told", told), field("Private note", note), el("label", { class: "long-check" }, address, el("span", {}, words))],
    action: "Ban player",
    kind: "danger",
  }, async () => {
    const hours = Number(term.value) || null;
    done = await send("players/ban", { user: p.id, hours, told: told.value, note: note.value, address: address.checked });
  });
  if (did) {
    const out = { gone: " They were disconnected.", coming: " They are on their way in, and are disconnected as they arrive." }[done.playing] ?? "";
    toast(`${named(p)} is banned${done.address ? `, and ${done.address} with them` : ""}.${out}`);
  }
  again();
}

async function lift(p, again) {
  const did = await dialog({
    title: `Lift the ban of ${named(p)}?`,
    words: "They may join again at once.",
    action: "Lift the ban",
  }, () => send("players/lift", { user: p.id }));
  if (did) toast(`${named(p)} may join again.`);
  again();
}

async function erase(p, again) {
  const did = await askPassword({
    title: `Delete the account of ${named(p)}?`,
    words: `They can do this themselves, in the game's menu. Everything kept of them is deleted: their name, how they log in, and what the game saved of them, with what they bought. The record of each sale stays, without their name. ${p.ban ? "Their ban stays too. " : ""}If they play, they are disconnected. It cannot be undone.`,
    action: "Delete the account",
    kind: "danger",
  }, (password) => send("players/delete", { user: p.id, password }));
  if (did) toast(`The account of user ${p.id} was deleted.`);
  again();
}

/** One player, drawn once; `fill` gives it how they are now. */
function one(again) {
  let now = null;
  const title = el("h2");
  const id = el("span", { class: "note" });
  const banned = el("span", {}, chip("Banned", "bad"));
  const list = facts();
  const links = el("div", { class: "actions" });
  const kicks = button("Kick", () => kick(now, again));
  const bans = button("Ban", () => ban(now, again), "quiet-danger");
  const lifts = button("Lift the ban", () => lift(now, again));
  const erases = button("Delete account", () => erase(now, again), "quiet-danger");
  const made = el("section", { class: "card", id: "player" },
    el("div", {}, title, id, " ", banned), list, links,
    el("div", { class: "more" }, el("div", { class: "actions" }, kicks, lifts, bans, erases)));
  const nothing = el("p", { class: "soft" }, "Choose a player to see more of them.");
  const parts = [...made.children];
  const show = (...given) => given[0] !== made.firstChild && put(made, ...given);
  made.fill = (p) => {
    if (p?.id !== now?.id) put(links, p && [linked("Saved data", `data/${p.id}`), linked("Purchases", `purchases/${p.id}`)]);
    now = p;
    if (!p) return show(nothing);
    show(...parts);
    set(title, named(p));
    set(id, p.display && p.display !== p.name ? `${p.display}, user ${p.id}` : `User ${p.id}`);
    banned.hidden = !p.ban;
    const here = p.now;
    const isIn = here && here.seconds !== null;
    list.fill([
      ["Now", here ? el("a", { href: `#servers/${here.server}` }, `${here.server} ${here.place}`) : "Not playing"],
      ["In for", isIn ? brief(here.seconds) : here ? "On their way in" : null],
      ["Route", isIn ? (here.websocket ? "WebSocket" : "QUIC") : null],
      ["Ping", isIn && here.ping !== null ? `${here.ping} ms` : null],
      ["Logs in with", ways(p.ways)],
      ["First joined", date(p.first)],
      ["Last seen", here ? null : p.last && when(p.last)],
      ["Time played", brief(p.played + (isIn ? here.seconds : 0))],
      ["Last address", p.address],
      ["Spent", p.spent],
      ["Ban ends", p.ban && until(p.ban.until)],
      ["Told", p.ban && (p.ban.told || "Nothing more")],
      ["Note", p.ban?.note || null],
      ["Address banned", p.ban?.address && `${p.ban.address}, until ${date(p.ban.address_until)}`],
    ]);
    kicks.hidden = !here;
    lifts.hidden = !p.ban;
    set(bans, p.ban ? "Change the ban" : "Ban");
  };
  made.gone = (words) => {
    now = null;
    put(made, el("p", { class: "soft" }, words));
  };
  return made;
}

export default {
  title: "Players",
  under: "",
  show(root, page) {
    let shown = "now";
    let chosen = Number(page.at) || null;
    // The places in the list where each page so far began.
    let pages = [null];
    let next = null;
    const known = new Map();
    const opens = new Map();
    const looks = new Map();
    const detail = one(() => (stop.now(), look.now()));
    const search = typed(el("input", { type: "search", id: "find", placeholder: "Name or user id", "aria-label": "Find a player", autocomplete: "off", spellcheck: "false" }), () => go([null]));
    const tabs = segments("Which players", Object.entries(LISTS).map(([id, list]) => [id, list.words]), shown, (id) => turn(id));
    const holder = el("div", { class: "card" });
    const back = button("Previous", () => go(pages.slice(0, -1)));
    const on = button("Next", () => go([...pages, next]));
    const pager = el("div", { class: "actions", hidden: true }, back, on);
    let list = null;
    root.append(el("div", { class: "finder level" }, tabs, search),
      el("div", { class: "beside-it" }, el("div", {}, holder), detail));

    const choose = (id) => {
      chosen = id;
      page.goes(String(id));
      look.now();
      draw();
      // On a phone it is under the list.
      if (detail.getBoundingClientRect().top > innerHeight - 80) detail.scrollIntoView({ behavior: "smooth" });
    };
    const opener = (p) => {
      if (!opens.has(p.id)) opens.set(p.id, el("button", { type: "button", class: "opens", click: () => choose(p.id) }));
      set(opens.get(p.id), named(p));
      return opens.get(p.id);
    };
    // What is left of one who was deleted, of which nothing says whether it is about them.
    const left = (p) => {
      if (!p.left) return !p.erased ? "–" : p.left === null ? "See each machine's log" : "Nothing";
      if (!looks.has(p.id)) looks.set(p.id, linked("", `data/${p.id}`));
      set(looks.get(p.id), p.left === 1 ? "1 entry" : `${number(p.left)} entries`);
      return looks.get(p.id);
    };
    const cells = {
      now: (p) => [`${p.server} ${p.place}`, ways(known.get(p.id)), p.seconds === null ? "On the way in" : brief(p.seconds), p.seconds === null ? "–" : p.websocket ? "WebSocket" : "QUIC", p.ping === null ? "–" : `${p.ping} ms`],
      everyone: (p) => [p.last === null ? "–" : when(p.last), ways(p.ways), brief(p.played)],
      banned: (p) => [until(p.until), p.told || "–"],
      deleted: (p) => [when(p.asked), !p.erased ? "Being erased" : p.next === null ? "Erased" : `Erased, looked again ${when(p.next)}`, left(p)],
    };
    let players = [];
    const draw = () => list.fill(players.map((p) => Object.assign([opener(p), String(p.id), ...cells[shown](p)], { chosen: p.id === chosen })));
    // How those who play log in does not change, and is asked once for each.
    const learn = async () => {
      const ask = players.filter((p) => !known.has(p.id)).slice(0, 50).map((p) => p.id);
      if (shown !== "now" || !ask.length) return;
      for (const id of ask) known.set(id, null);
      try {
        const given = await read(`players/ways?users=${ask.join(",")}`, true);
        for (const id of ask) known.set(id, given.ways[id]);
        draw();
      } catch {
        for (const id of ask) known.delete(id);
      }
    };
    const path = () => {
      const from = pages.at(-1);
      const asks = new URLSearchParams({ text: search.value, from: midnight(), ...from });
      return `players/${shown}?${asks}`;
    };
    // What an answer is to, so that one to what was asked before is let go of.
    let asked = "";
    let under = "";
    const stop = page.watch(() => (asked = path()), (given) => {
      if (asked !== path()) return stop.now();
      if (shown === "now") {
        const all = given.all === null ? "" : `, ${number(given.all)} in all`;
        if (!search.value) under = `${number(given.players.length)} playing now${all}`;
        page.under(under);
      }
      players = given.players;
      next = given.next ?? null;
      pager.hidden = pages.length < 2 && !next;
      back.disabled = pages.length < 2;
      on.disabled = !next;
      draw();
      learn();
    }, (error) => error.status !== 401 && toast(error.message, "bad"));
    detail.fill(null);
    const look = page.watch(() => (chosen ? `players/one?user=${chosen}` : null), (p) => {
      if (p.id === chosen) detail.fill(p);
      else look.now();
    }, (error) => error.status === 404 && detail.gone(error.message));
    const go = (to) => {
      pages = to;
      return stop.now();
    };
    const turn = (id) => {
      shown = id;
      const { columns, none } = LISTS[id];
      list = table(columns, { least: id === "now" ? 720 : 560, most: 50, none });
      players = [];
      pager.hidden = true;
      put(holder, list, pager);
      go([null]);
    };
    turn(shown);
  },
};
