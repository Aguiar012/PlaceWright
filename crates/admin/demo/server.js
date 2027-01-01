// What answers the panel's page in its demo, in place of a server: each route of the panel's
// API, with answers of the same shape, out of a made-up game that is in this page alone. A
// test in src/page.rs looks for a route that is missing, and `tests/browser/admin-demo.mjs`
// of the server's crate compares the shapes with a real panel's.
import fields from "./fields.js";
import { GAME, Game, ORIGIN, OWN_ADDRESS } from "./game.js";

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const PAGE = 50;
const MOST_EVENTS = 8;
// How long the made-up server is away when it restarts.
const AWAY = 3500;
const MOST_RANK = 9_007_199_254_740_992;

/** Why something is not done, as the panel's server answers it. */
class Refusal extends Error {
  constructor(status, words, more = {}) {
    super(words);
    this.status = status;
    this.more = more;
  }
}
const wrong = (words) => new Refusal(400, words);
const gone = (words) => new Refusal(404, words);
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const quoted = (words) => (words ? `: "${words}"` : "");
const has = (text, part) => String(text ?? "").toLowerCase().includes(part);
const count = (n, unit) => `${n} ${unit}${n === 1 ? "" : "s"}`;

function wordsOf(given) {
  const words = String(given ?? "").trim();
  if ([...words].length > 250) throw wrong("What players are told may have 250 characters at most.");
  return words;
}

const FILE = {
  "max-players": 16, "ready-server": true, "keep-empty-servers": false, chat: true, "agent-timeout": 5,
  login: ["guest", "steam", "google", "email"], "google-client": "coastline.apps.example.com", "google-client-secret": "kept", "google-web-client": null,
  listen: "0.0.0.0:50000", "page-origin": ORIGIN, "allow-origin": null, "plain-http": null, "no-quic-warning": null,
  "admin-listen": "127.0.0.1:50443", "admin-origin": ORIGIN,
};
const DEFAULTS = { "max-players": 50, chat: true, "agent-timeout": 3, login: ["guest", "steam", "google", "email"], listen: "127.0.0.1:0", "admin-listen": "127.0.0.1:50443" };
const MACHINE = [
  ["users-url", "Postgres", "It may hold a password"], ["certificate", "fullchain.pem", "A file on the server"], ["private-key", "privkey.pem", "Holds a secret"],
  ["game-key", "game-key", "Holds a secret"], ["save", "save", "A folder on the server"], ["admin-panel", "On", "Turned off, it could not be turned on from here"],
  ["agent-secret", "In the save folder", "Holds a secret"], ["data-url", "Postgres", "It may hold a password"],
  ...["server-ports", "redis-url", "payments", "secrets"].map((name) => [name, "On each machine of game servers", "Each machine has its own file"]),
  ["pack", "server-pack", "A folder on the server"], ["web-root", "web", "A folder on the server"],
].map(([name, value, why]) => ({ name, value, why }));

const STEPS = (hours) => (hours <= 2 ? MINUTE : hours <= 24 ? 10 * MINUTE : HOUR);
function span(hours, now) {
  const step = STEPS(hours);
  const length = (hours * HOUR) / step;
  const end = (Math.floor(now / step) + 1) * step;
  return { from: end - length * step, step, length };
}

/** A sum of prices, as the panel writes it. */
function money(sales) {
  const parts = sales.reduce((sum, sale) => sum + Math.round(Number(sale.amount.slice(1)) * 100), 0);
  return parts ? `$${(parts / 100).toLocaleString("en-US", { minimumFractionDigits: 2 })}` : "";
}

/** How the panel shows a saved value, and whether it is JSON. */
function readable(value) {
  try {
    return [JSON.stringify(JSON.parse(value), null, 2), true];
  } catch {
    return [value, false];
  }
}

function toKeep(typed) {
  try {
    return JSON.stringify(JSON.parse(typed));
  } catch (error) {
    // Browsers say where it is each in their own way.
    const at = /position (\d+)/.exec(error.message);
    const line = /line (\d+)/.exec(error.message)?.[1] ?? (at ? typed.slice(0, Number(at[1])).split("\n").length : typed.split("\n").length);
    throw wrong(`Line ${line}: this is not JSON.`);
  }
}

/** The made-up server, which a page or a test asks with `ask`. */
export class Server {
  constructor() {
    const game = (this.game = new Game());
    const { now } = game;
    this.login = { name: "admin", password: "only-a-demonstration" };
    this.isIn = false;
    this.file = structuredClone(FILE);
    this.began = structuredClone(FILE);
    this.revision = 1;
    this.restarted = null;
    this.restartAt = null;
    this.awayUntil = 0;
    this.limits = { tries: 5, wait: 15, idle: 30, life: 720, allowed: "" };
    this.sessions = [{ browser: "Safari, iPhone", address: "192.0.2.77", seen: now - 3 * HOUR, own: false }];
    this.attempts = [
      { at: now - 3 * HOUR, address: "192.0.2.77", outcome: "signed-in", times: 1 },
      { at: now - 14 * HOUR, address: "203.0.113.9", outcome: "must-wait", times: 12 },
      { at: now - 14 * HOUR - 4000, address: "203.0.113.9", outcome: "wrong", times: 5 },
      { at: now - 2 * DAY, address: OWN_ADDRESS, outcome: "signed-in", times: 1 },
    ];
    this.actions = [
      { at: now - 19 * HOUR, address: "192.0.2.77", action: "Banned a player for 3 days, and their address: \"Be kind in chat. See you in three days.\"" },
      { at: now - 2 * DAY, address: OWN_ADDRESS, action: "Changed max-players from 12 to 16" },
      { at: now - 30 * DAY, address: "the server’s machine", action: "Set the username and the password with admin set-password" },
    ];
    game.most = this.file["max-players"];
  }

  /** Answers a request, as `[status, answer]`. Throws where a server that is away would not. */
  ask(method, path, query, body) {
    const { game } = this;
    if (this.restartAt && Date.now() >= this.restartAt) this.restartNow();
    if (Date.now() < this.awayUntil) throw new TypeError("The server is restarting.");
    game.goOn();
    const act = ROUTES[`${method} ${path}`];
    try {
      if (!act) throw gone("There is no such path.");
      if (!OPEN.includes(path) && !this.isIn) throw new Refusal(401, "Sign in first.");
      return [200, act.call(this, body ?? query, game)];
    } catch (error) {
      if (!(error instanceof Refusal)) throw error;
      return [error.status, { error: error.message, ...error.more }];
    }
  }

  record(action) {
    this.actions.unshift({ at: this.game.now, address: OWN_ADDRESS, action });
    this.game.log("info", "admin", action);
  }

  again(password) {
    if (password !== this.login.password) throw new Refusal(403, "The password is wrong.");
  }

  restartNow() {
    this.restartAt = null;
    this.awayUntil = Date.now() + AWAY;
    this.began = structuredClone(this.file);
    this.restarted = { failed: null };
    this.game.restart();
  }

  // ---- Parts of more than one answer

  room() {
    return this.game.machines.reduce((sum, m) => sum + (m.most ?? 0), 0);
  }

  servers() {
    const { game } = this;
    return game.servers.map((s) => {
      const load = game.load(s);
      return {
        id: s.id, place: GAME, reserved: false, job: s.job, machine: s.machine, port: s.port,
        state: s.state, mark: s.state === "Running" ? "good" : "warn", up: Math.floor((game.now - s.at) / 1000), most: s.most,
        steps: load.steps, slowest: Math.round(load.slowest * 10) / 10, memory: Math.round(load.memory),
        players: game.on(s.id).map(({ id, name }) => ({ id, name })),
      };
    });
  }

  advice(m) {
    return m.came?.warns && !this.file["no-quic-warning"] ? `Open UDP ports ${m.ports} on its firewall, and forward them to it on its router.` : null;
  }

  machines(all) {
    const { game } = this;
    return game.machines.filter((m) => all || m.name).map((m) => {
      const load = game.machineLoad(m);
      return {
        name: m.name ?? "Coordinator", servers: game.servers.filter((s) => s.machine === m.name).length, most: m.most ?? null, ports: m.ports ?? null, at: null,
        heard: m.name ? 0 : null, load: { processor: load.processor, memory: [load.memory, m.memory], disk: m.disk },
        came: m.came ?? null, advice: this.advice(m),
      };
    });
  }

  where(one) {
    const { now } = one;
    return { server: now.server, place: GAME, ping: now.ping, websocket: now.websocket, seconds: Math.max(0, Math.floor((this.game.now - now.at) / 1000)) };
  }

  shown(one) {
    const { id, name, display, first, last, address, ways, played } = one;
    return { id, name, display, first, last: one.now ? this.game.now : last, address, ways, played };
  }

  one(id) {
    const found = this.game.players.get(Number(id));
    if (!found) throw gone("There is no player with that id.");
    return found;
  }

  barred(one) {
    if (one.ban?.until && one.ban.until < this.game.now) one.ban = null;
    return one.ban;
  }

  server(id) {
    const found = this.game.servers.find((s) => s.id === Number(id));
    if (!found) throw wrong("It is gone.");
    return found;
  }

  /** A page of players, the newest first by `of`, after the place that `query` has. */
  people(query, all, of) {
    const text = (query.text ?? "").trim().toLowerCase();
    const found = all.filter((one) => has(one.name, text) || has(one.display, text) || String(one.id) === text);
    found.sort((a, b) => of(b) - of(a) || b.id - a.id);
    const begin = query.id ? found.findIndex((one) => one.id === Number(query.id)) + 1 : 0;
    const page = found.slice(begin, begin + PAGE);
    const last = page.at(-1);
    return [page, found.length > begin + PAGE ? { at: of(last), id: last.id } : null];
  }

  entry(at) {
    return this.game.entries.get(this.game.name({ ...at, ordered: at.ordered === true || at.ordered === "true" }));
  }

  playsOf(ids) {
    const all = ids.map((id) => this.game.players.get(Number(id))).filter((one) => one?.now);
    return all.map((one) => ({ user: one.id, server: one.now.server, name: one.name }));
  }

  older(entry, before = null) {
    const begin = before ? entry.versions.findIndex((v) => v.version === before) + 1 : entry.versions[0].removed ? 0 : 1;
    const all = entry.at.ordered ? [] : entry.versions.slice(begin);
    return { older: all.slice(0, 20).map(({ version, saved, removed, here }) => ({ version, saved, removed, here })), more: all.length > 20 };
  }

  found(entry) {
    const [latest] = entry.versions;
    const about = [...new Set([...entry.users, ...(entry.at.key.match(/\d+/g) ?? []).map(Number)])];
    const [value, editable] = readable(latest.value);
    return {
      at: entry.at, about, playing: this.playsOf(about), versions: this.older(entry),
      latest: latest.removed ? null : { version: latest.version, value, editable, bytes: new TextEncoder().encode(latest.value).length, saved: latest.saved, users: entry.users, metadata: null },
    };
  }

  /** Writes over the version that the page had, or refuses with what is there now. */
  change(given, value, said) {
    const entry = this.entry(given.at);
    if (!entry) throw gone("There is no such entry now.");
    const now = entry.versions[0].removed ? null : entry.versions[0].version;
    if (now !== given.version) {
      throw new Refusal(409, "This entry was saved again since it was shown here, so nothing was changed.", { now: this.found(entry) });
    }
    if (value === entry.versions[0].value) throw wrong("Nothing is changed.");
    const words = said(entry.versions[0].value);
    this.game.write(entry.at, value, this.game.now, { here: true });
    this.record(words);
    return {};
  }

  sold({ from = 0, until = Infinity }) {
    return this.game.sales.filter((sale) => sale.at >= Number(from) && sale.at < Number(until));
  }

  figures(hours, of) {
    const { from, step, length } = span(hours, this.game.now);
    const all = Array.from({ length }, (_, i) => of(i === length - 1 ? this.game.now : from + i * step));
    return Object.fromEntries(["players", "processor", "memory", "received", "sent", "steps", "slowest"].map((name) => [name, all.map((one) => one?.[name] ?? null)]));
  }

  /** How the whole game does at a time. */
  whole(at) {
    const { game } = this;
    const loads = game.ran(at).map((s) => game.load(s, at));
    const players = game.toNow((at) => game.wanted(at), game.playing().length, at);
    return {
      players, processor: null, memory: null, received: null, sent: null,
      steps: loads.length ? Math.min(...loads.map((l) => l.steps)) : 60, slowest: loads.length ? Math.max(...loads.map((l) => l.slowest)) : null,
    };
  }
}

const OPEN = ["front", "sign-in", "sign-out"];
const storeWords = (at) => `${at.store || "the global data store"}${at.ordered ? " (ordered)" : ""}${at.scope === "global" ? "" : `, scope ${at.scope}`}, ${at.key}`;
const says = (value) => (value === null ? "unset" : Array.isArray(value) ? value.join(", ") : String(value));
const allFields = fields.flatMap((group) => group.fields);

const ROUTES = {
  "GET front": () => ({ name: GAME, address: new URL(ORIGIN).host, icon: "icon.png" }),
  "POST sign-in"({ name, password }, game) {
    const right = name.trim() === this.login.name && password === this.login.password;
    this.attempts.unshift({ at: game.now, address: OWN_ADDRESS, outcome: right ? "signed-in" : "wrong", times: 1 });
    if (!right) throw new Refusal(403, "The username or the password is wrong.");
    this.isIn = true;
    this.sessions = [{ browser: "This browser", address: OWN_ADDRESS, seen: game.now, own: true }, ...this.sessions.filter((s) => !s.own)];
    return {};
  },
  "POST sign-out"() {
    this.isIn = false;
    return {};
  },
  "GET who"() {
    return { name: this.login.name };
  },
  "GET game"(_, game) {
    return {
      state: "Running", version: "Build 4c1e90ab", up_seconds: Math.floor((game.now - game.started) / 1000), players: game.playing().length, servers: game.servers.length,
      restarts_in: this.restartAt && Math.ceil((this.restartAt - Date.now()) / 1000),
    };
  },

  // ---- Overview
  "GET overview"(query, game) {
    const from = Number(query.from);
    const today = this.sold({ from }).filter((sale) => sale.state === "given");
    const crashes = game.crashes.filter((crash) => crash.at >= from);
    const people = [...game.players.values()];
    const warned = game.machines.find((m) => this.advice(m));
    const done = this.actions.slice(0, MOST_EVENTS).map(({ at, action }) => ({ at, words: action }));
    const fell = game.crashes.map(({ at, server, players }) => ({ at, bad: `Game server ${server} crashed.`, words: `${count(players, "player")} lost their connection` }));
    const chart = span(24, game.now);
    return {
      wrong: warned ? [{
        mark: "warn", title: `QUIC is not getting through to ${warned.name}.`, go: "servers",
        words: `${warned.came.websocket} of its last ${warned.came.of} players came by WebSocket, so the game is less smooth for them. ${this.advice(warned)}`,
      }] : [],
      today: {
        players: [people.filter((one) => one.now || one.last >= from).length, people.filter((one) => one.first >= from).length],
        servers: game.servers.length, room: this.room(), crashes: crashes.length, crashed: crashes.length ? [crashes.at(-1).server, crashes.at(-1).at] : null,
        sales: { orders: today.length, money: money(today) },
      },
      servers: this.servers(), machines: this.machines(true),
      events: [...game.events.slice(-MOST_EVENTS), ...fell, ...done].sort((a, b) => b.at - a.at).slice(0, MOST_EVENTS),
      chart: { from: chart.from, step: chart.step, values: this.figures(24, (at) => this.whole(at)).players },
    };
  },
  "POST announce"({ text }, game) {
    const words = wordsOf(text);
    if (!words) throw wrong("There is nothing to announce.");
    this.record(`Announced to all players${quoted(words)}`);
    return { servers: game.servers.length, failed: null };
  },

  // ---- Game servers
  "GET servers"() {
    return { places: [{ id: 1, name: GAME }], room: this.room(), servers: this.servers(), machines: this.machines(false), agents: true };
  },
  "POST servers/start"(_, game) {
    const free = game.machines.filter((m) => m.name).map((m) => [m, m.most - game.servers.filter((s) => s.machine === m.name).length]).sort((a, b) => b[1] - a[1])[0];
    if (!free[1]) throw wrong("Every machine has as many game servers as it may.");
    this.record(`Started a game server of ${GAME}`);
    return { server: game.serve(free[0].name, game.now).id };
  },
  "POST servers/drain"({ server }) {
    const found = this.server(server);
    this.record(`Drained game server ${found.id} (${GAME})`);
    found.state = "Draining";
    return {};
  },
  "POST servers/stop"({ server, message }, game) {
    const found = this.server(server);
    this.record(`Stopped game server ${found.id} (${GAME})${quoted(wordsOf(message))}`);
    for (const one of game.on(found.id)) game.leave(one);
    found.state = "Stopping";
    found.until = game.now + 3000;
    return {};
  },

  // ---- Players
  "GET players/now"(query, game) {
    const text = (query.text ?? "").trim().toLowerCase();
    const found = game.playing().filter((one) => has(one.name, text) || String(one.id) === text);
    found.sort((a, b) => a.now.server - b.now.server || a.now.at - b.now.at);
    return { players: found.map((one) => ({ ...this.where(one), id: one.id, name: one.name })), all: game.players.size };
  },
  "GET players/ways"({ users }, game) {
    return { ways: Object.fromEntries(users.split(",").map((id) => [id, game.players.get(Number(id))?.ways ?? []])) };
  },
  "GET players/everyone"(query, game) {
    const [players, next] = this.people(query, [...game.players.values()], (one) => (one.now ? game.now : one.last));
    return { players: players.map((one) => this.shown(one)), next };
  },
  "GET players/banned"(query, game) {
    const [players, next] = this.people(query, [...game.players.values()].filter((one) => this.barred(one)), (one) => one.ban.made);
    return { players: players.map((one) => ({ ...one.ban, id: one.id, name: one.name })), next };
  },
  "GET players/one"({ user }, game) {
    const one = this.one(user);
    const spent = money(game.sales.filter((sale) => sale.user === one.id && sale.state === "given"));
    return { ...this.shown(one), now: one.now && this.where(one), ban: this.barred(one), spent: spent || null };
  },
  "POST players/kick"({ user, message }, game) {
    const one = this.one(user);
    if (!one.now) throw wrong("They are not playing now.");
    this.record(`Kicked ${one.name} (user ${one.id})${quoted(wordsOf(message))}`);
    game.leave(one);
    return {};
  },
  "POST players/ban"({ user, hours, told, note, address }, game) {
    const one = this.one(user);
    const until = hours ? game.now + hours * HOUR : null;
    one.ban = {
      until, told: told.trim(), note: note.trim(), made: game.now, address: address ? one.address : null,
      address_until: address ? Math.min(until ?? Infinity, game.now + 30 * DAY) : null,
    };
    const long = !hours ? "for good" : hours % 24 ? `for ${count(hours, "hour")}` : `for ${count(hours / 24, "day")}`;
    this.record(`Banned ${one.name} (user ${one.id}) ${long}${address ? ", and their address" : ""}${quoted(one.ban.told)}`);
    const playing = one.now ? "gone" : null;
    game.leave(one);
    return { playing, address: one.ban.address };
  },
  "GET players/deleted"({ text }, game) {
    const all = game.deleted.filter((one) => !text || String(one.id) === text.trim());
    return { players: all.map((one) => ({ ...one, erased: game.now - one.asked > 5000, next: one.asked + HOUR > game.now ? one.asked + HOUR : null })) };
  },
  "POST players/delete"({ user, password }, game) {
    this.again(password);
    const one = this.one(user);
    this.record(`Deleted the account of user ${one.id}`);
    game.erase(one);
    return {};
  },
  "POST players/lift"({ user }) {
    const one = this.one(user);
    if (!this.barred(one)) throw wrong("That player is not banned any more.");
    one.ban = null;
    this.record(`Lifted the ban of ${one.name} (user ${one.id})`);
    return {};
  },

  // ---- Performance
  "GET performance"(_, game) {
    const line = (name, server, now, memory_total, disk_free) => ({ name, server, now, memory_total, disk_free });
    const lines = game.machines.flatMap((m) => [
      line(m.name ?? "Coordinator", null, game.machineLoad(m), m.memory, m.disk[1] - m.disk[0]),
      ...game.servers.filter((s) => s.machine === m.name).map((s) => line(`Server ${s.id}`, s.id, game.load(s), null, null)),
    ]);
    return { lines };
  },
  "GET performance/charts"(query, game) {
    const hours = Number(query.hours);
    const { from, step } = span(hours, game.now);
    const machines = game.machines.map((m, i) => ({ id: i + 1, name: m.name ?? "Coordinator", at: 0, of: (at) => game.machineLoad(m, at) }));
    const servers = [...game.servers, ...game.ended.filter((s) => s.end > from)].map((s) => ({
      id: 1000 + s.id, name: `Server ${s.id}`, at: s.at, of: (at) => (at < s.at || (s.end && at > s.end) ? null : game.load(s, at)),
    }));
    const all = query.of === "servers" ? servers : query.of === "machines" ? machines : [...machines, ...servers].filter((one) => String(one.id) === query.of);
    const choice = (one) => [one.id, one.name, one.at];
    return {
      from, step, left_out: Math.max(0, all.length - 4),
      lines: all.slice(0, 4).map((one) => ({ id: one.id, name: one.name, server: one.at !== 0, values: this.figures(hours, one.of) })),
      game: this.figures(hours, (at) => this.whole(at)), machines: machines.map(choice), servers: servers.map(choice),
    };
  },

  // ---- Log
  "GET log"(query, game) {
    const most = Math.min(Number(query.most ?? 100), 500);
    const words = (query.words ?? "").toLowerCase();
    const after = Number(query.after ?? 0);
    const before = Number(query.before ?? Infinity);
    const found = [];
    let older = null;
    for (let i = game.lines.length - 1; i >= 0; i--) {
      const line = game.lines[i];
      if (line.at >= before) continue;
      if (line.at <= after) break;
      if (query.level && line.level !== query.level) continue;
      if (query.writer && line.writer !== query.writer) continue;
      if (query.scripts === "true" && line.script === null) continue;
      if (!has(line.text, words)) continue;
      if (found.length === most) {
        older = found.at(-1).at;
        break;
      }
      found.push(line);
    }
    return {
      lines: found.map((line) => ({ ...line, at: String(line.at) })), older: older && String(older), end: String(game.lines.at(-1).at),
      writers: [...new Set(["coordinator", "admin", ...game.lines.map((line) => line.writer)])], fault: null,
    };
  },

  // ---- Purchases
  "GET purchases"(query) {
    const text = (query.text ?? "").trim().toLowerCase();
    const wanted = this.sold(query).filter((sale) => (query.declined !== "true" || sale.state === "declined") &&
      (!text || String(sale.user) === text || [sale.name, sale.item, sale.payment, sale.receipt].some((one) => has(one, text))));
    const begin = query.after ? wanted.findIndex((sale) => sale.payment === query.after) + 1 : 0;
    const sales = wanted.slice(begin, begin + PAGE);
    return { shared: true, sales, next: wanted.length > begin + PAGE ? sales.at(-1).payment : null };
  },
  "GET purchases/orders"(query, game) {
    const text = (query.text ?? "").trim().toLowerCase();
    return { orders: game.orders.filter((order) => !text || String(order.user) === text || [order.name, order.item, order.payment].some((one) => has(one, text))), more: false };
  },
  "GET purchases/totals"(query) {
    const all = this.sold(query);
    const given = all.filter((sale) => sale.state === "given");
    const sum = money(given);
    const cents = Number(sum.replace(/[$,]/g, "")) * 100;
    return {
      given: given.length, declined: all.length - given.length, robux: given.reduce((n, sale) => n + sale.robux, 0), money: sum ? [sum] : [],
      average: given.length ? `$${(Math.round(cents / given.length) / 100).toFixed(2)}` : null, unpriced: 0, at_least: false,
    };
  },

  // ---- Player data
  "GET data": () => ({ shared: true }),
  "GET data/people"(query, game) {
    const [people, next] = this.people({ text: query.text }, [...game.players.values()], (one) => (one.now ? game.now : one.last));
    return { people: people.slice(0, 20).map((one) => ({ id: one.id, name: one.name, display: one.display, seen: one.now ? game.now : one.last })), more: people.length > 20 || next !== null };
  },
  "GET data/playing"({ users }) {
    return { playing: this.playsOf((users ?? "").split(",").filter(Boolean)) };
  },
  "GET data/of"({ user }, game) {
    const all = [...game.entries.values()].filter((entry) => entry.users.includes(Number(user)) || entry.at.key === user);
    return { entries: all.map((entry) => ({ at: entry.at, saved: entry.versions[0].saved, removed: entry.versions[0].removed })), more: false };
  },
  "GET data/stores"({ prefix = "", ordered }, game) {
    const stores = new Map();
    for (const { at, versions } of game.entries.values()) {
      if (at.ordered === (ordered === "true") && at.store.startsWith(prefix)) stores.set(at.store, Math.max(stores.get(at.store) ?? 0, versions[0].saved));
    }
    return { stores: [...stores].sort(([a], [b]) => (a < b ? -1 : 1)).map(([name, saved]) => ({ name, saved })), more: false };
  },
  "GET data/keys"(query, game) {
    const all = [...game.entries.values()].filter(({ at, versions }) => at.store === query.store && !at.ordered && (!query.scope || at.scope === query.scope) && (query.removed === "true" || !versions[0].removed));
    const keys = all.map(({ at }) => (query.scope ? at.key : `${at.scope}/${at.key}`)).filter((key) => key.startsWith(query.prefix ?? "") && (!query.after || key > query.after)).sort();
    return { keys: keys.slice(0, PAGE), more: keys.length > PAGE };
  },
  "GET data/ranks"(query, game) {
    const way = query.least === "true" ? 1 : -1;
    const all = [...game.entries.values()].filter(({ at }) => at.ordered && at.store === query.store && at.scope === (query.scope || "global") && at.key.startsWith(query.prefix ?? ""));
    const ranks = all.map(({ at, versions }) => ({ key: at.key, value: Number(versions[0].value) })).sort((a, b) => way * (a.value - b.value) || (a.key < b.key ? -1 : 1));
    const begin = query.after ? ranks.findIndex((one) => one.key === query.after) + 1 : 0;
    return { ranks: ranks.slice(begin, begin + PAGE), more: ranks.length > begin + PAGE };
  },
  "GET data/entry"(query, game) {
    const entry = query.path ? [...game.entries.values()].find(({ at }) => at.store === query.store && !at.ordered && `${at.scope}/${at.key}` === query.path) : this.entry(query);
    if (!entry) throw gone("There is no such entry now.");
    return this.found(entry);
  },
  "GET data/versions"(query) {
    const entry = this.entry(query);
    if (!entry) throw gone("There is no such entry now.");
    return this.older(entry, query.before);
  },
  "GET data/version"(query) {
    const found = this.entry(query)?.versions.find((version) => version.version === query.version);
    if (!found) throw gone("That version is no longer kept.");
    return { value: readable(found.value)[0] };
  },
  "POST data/save"(given, game) {
    let value;
    if (given.at.ordered) {
      const whole = given.value.trim();
      if (!/^-?\d+$/.test(whole) || Math.abs(Number(whole)) > MOST_RANK) throw wrong("An ordered store holds whole numbers alone, as 1200.");
      value = String(Number(whole));
    } else {
      value = toKeep(given.value);
    }
    this.again(given.password);
    const one = given.kick && game.players.get(given.kick);
    if (one?.now) {
      this.record(`Kicked ${one.name} (user ${one.id})`);
      game.leave(one);
    }
    return this.change(given, value, (before) => `Changed ${storeWords(given.at)}${given.at.ordered ? `, from ${before} to ${value}` : ""}`);
  },
  "POST data/erase"({ at, password }, game) {
    this.again(password);
    if (!this.entry(at)) throw gone("There is no such entry any more.");
    game.entries.delete(game.name(at));
    this.record(`Erased ${storeWords(at)} with its older versions`);
    return {};
  },
  "POST data/put-back"(given) {
    this.again(given.password);
    const old = this.entry(given.at)?.versions.find((version) => version.version === given.put);
    if (!old) throw gone("That version is no longer kept.");
    return this.change(given, old.value, () => `Put back an older version of ${storeWords(given.at)}`);
  },

  // ---- Settings
  "GET settings"() {
    const { file, began } = this;
    const shown = (f) => (f.kind === "secret" ? { ...f, flag: false, set: file[f.name] !== null } : { ...f, flag: false, value: file[f.name], default: DEFAULTS[f.name] ?? null });
    const waits = allFields.filter((f) => f.effect === "restart" && !same(file[f.name], began[f.name]));
    return {
      file: "/opt/coastline/server.toml", revision: String(this.revision), locked: null, wrong: null, undone: null,
      groups: fields.map((group) => ({ title: group.title, fields: group.fields.map(shown) })), machine: MACHINE,
      waiting: waits.sort((a, b) => (a.name < b.name ? -1 : 1)).map((f) => ({ name: f.name, values: f.kind === "secret" ? null : [began[f.name], file[f.name]] })),
    };
  },
  "POST settings"({ revision, changes, password }, game) {
    const given = Object.entries(changes).map(([name, value]) => [allFields.find((f) => f.name === name), value]);
    for (const [f, value] of given) {
      if (f.kind === "number" && value !== null && !(Number.isInteger(value) && value > 0)) throw wrong(`${f.name}: it must be a whole number above 0.`);
      if (f.name === "agent-timeout" && value > 10) throw wrong("The server would not start with that: agent-timeout must be from 1 to 10");
      if (f.name === "login" && !value.length) throw wrong("The server would not start with that: login needs one way at least");
    }
    if (given.some(([f]) => f.guarded)) this.again(password);
    if (revision !== String(this.revision)) throw new Refusal(409, "The file has changed since this page read it. Look at it as it is now, then save again.");
    const differ = given.filter(([f, value]) => !same(this.file[f.name], value));
    if (!differ.length) throw wrong("Nothing is changed.");
    this.record(`Changed ${differ.map(([f, value]) => (f.kind === "secret" ? f.name : `${f.name} from ${says(this.file[f.name])} to ${says(value)}`)).join("; ")}`);
    for (const [f, value] of differ) this.file[f.name] = value;
    this.revision += 1;
    game.most = this.file["max-players"] ?? DEFAULTS["max-players"];
    return {};
  },

  // ---- The restart
  "GET restart"(_, game) {
    return { started: Math.round(game.started), restarted: this.restarted, restarts_in: this.restartAt && Math.ceil((this.restartAt - Date.now()) / 1000) };
  },
  "POST restart"({ password, warn }, game) {
    this.again(password);
    this.record(warn ? `Asked for a restart of the game in ${warn} seconds` : "Restarted the game");
    const told = game.playing().length;
    if (warn) this.restartAt = Date.now() + warn * 1000;
    else this.restartNow();
    return { restarts_in: warn, told };
  },
  "POST restart/call-off"() {
    if (!this.restartAt) throw wrong("No restart is coming.");
    this.restartAt = null;
    this.record("Called off the restart");
    return {};
  },

  // ---- Admin access
  "GET access"(_, game) {
    for (const session of this.sessions) if (session.own) session.seen = game.now;
    return {
      name: this.login.name, address: OWN_ADDRESS, listen: this.began["admin-listen"] ?? DEFAULTS["admin-listen"], limits: this.limits,
      sessions: this.sessions, attempts: this.attempts.slice(0, 200), actions: this.actions.slice(0, 200),
    };
  },
  "POST access/login"({ password, name, new_password: fresh }) {
    this.again(password);
    const now = name.trim();
    if (!now) throw wrong("The username must not be empty.");
    if (fresh && [...fresh].length < 14) throw wrong("The password must have at least 14 characters.");
    const [renames, changes] = [now !== this.login.name, Boolean(fresh)];
    if (!renames && !changes) throw wrong("Nothing is changed.");
    this.login = { name: now, password: fresh || this.login.password };
    this.sessions = this.sessions.filter((s) => s.own);
    this.record(renames ? `Changed the username to ${now}${changes ? ", and the password" : ""}` : "Changed the password");
    return {};
  },
  "POST access/limits"({ password, allowed, ...numbers }) {
    const fresh = allowed.split(/[\s,]+/).filter(Boolean).join(", ");
    if (fresh && !fresh.split(", ").some((one) => one.startsWith("192.0.2."))) {
      throw wrong(`That would shut you out: your address, ${OWN_ADDRESS}, is not among them.`);
    }
    this.again(password);
    const next = { ...numbers, allowed: fresh };
    const names = { tries: "wrong passwords before a wait", wait: "the wait", idle: "the sign-out after no activity", life: "the sign-out in any case", allowed: "the addresses allowed" };
    const word = (key, value) => (key === "tries" ? value : key === "allowed" ? value || "any" : `${value} minutes`);
    const said = Object.keys(names).filter((key) => next[key] !== this.limits[key]).map((key) => `${names[key]} from ${word(key, this.limits[key])} to ${word(key, next[key])}`);
    if (!said.length) throw wrong("Nothing is changed.");
    this.limits = next;
    this.record(`Changed ${said.join("; ")}`);
    return { limits: this.limits };
  },
  "POST access/sign-out-others"({ password }) {
    this.again(password);
    this.sessions = this.sessions.filter((s) => s.own);
    this.record("Signed out every other session");
    return {};
  },
};

/** The names of all routes there are, as `GET front`. */
export const routes = Object.keys(ROUTES);
