// The made-up game that the demo of the panel shows: its players, servers, sales, saved data
// and log, and how they go on by themselves. No name or address in it is anyone's.

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const MB = 2 ** 20;
const GB = 2 ** 30;

export const GAME = "Coastline Racing";
export const ORIGIN = "https://play.example.com";
/** Where whoever looks at the demo is said to be. */
export const OWN_ADDRESS = "192.0.2.10";
const WARM = ["Nova", "Pixel", "Turbo", "Comet", "Maple", "Echo", "Rocket", "Misty", "Blaze", "Cosmic", "Lucky", "Velvet", "Sunny", "Frost", "Jade", "Copper", "Drift", "Ember", "Lunar", "Zippy"];
const NOUN = ["Fox", "Rider", "Otter", "Falcon", "Panda", "Wolf", "Badger", "Kite", "Racer", "Lynx", "Heron", "Tiger", "Gecko", "Raven", "Moose", "Koala"];
const PRODUCTS = [["500 coins", 80, "$0.99"], ["2,500 coins", 320, "$3.99"], ["Neon underglow", 160, "$1.99"], ["Gold paint", 240, "$2.99"], ["Season pass", 800, "$9.99"]];
const CARS = ["Hatchback", "Roadster", "Rally", "Muscle", "Buggy", "Hypercar"];
const PAINTS = ["Red", "Sky", "Lime", "Sunset", "Gold", "Midnight"];

/** Servers that ran before the first that are known. */
const BEFORE = [[11, "fra-1"], [13, "fra-1"], [12, "nyc-1"], [14, "nyc-1"]].map(([id, machine]) => ({ id, machine }));

/** How many play on each server at the start. */
const AT_FIRST = [14, 12, 9, 6];

/** Numbers that are the same each time for the same seed. */
function dice(seed) {
  let at = seed >>> 0;
  const next = () => {
    at = (at + 0x6d2b79f5) >>> 0;
    let n = Math.imul(at ^ (at >>> 15), 1 | at);
    n = (n + Math.imul(n ^ (n >>> 7), 61 | n)) ^ n;
    return ((n ^ (n >>> 14)) >>> 0) / 2 ** 32;
  };
  return { next, whole: (least, most) => least + Math.floor(next() * (most - least + 1)), of: (all) => all[Math.floor(next() * all.length)] };
}

/** From 0 to 1, going slowly from one number to the next as `at` goes up by 1. */
function wave(seed, at) {
  const from = Math.floor(at);
  const [a, b] = [from, from + 1].map((n) => dice(seed * 7919 + n).next());
  const part = (1 - Math.cos((at - from) * Math.PI)) / 2;
  return a + (b - a) * part;
}

const hex = (d, n) => Array.from({ length: n }, () => d.whole(0, 15).toString(16)).join("");
const compact = (value) => JSON.stringify(value);

export class Game {
  constructor(now = Date.now()) {
    this.d = dice(now);
    this.now = now;
    this.next = { server: 41, version: 1, user: 1000, line: 0 };
    this.started = now - 4 * DAY - 6 * HOUR;
    this.machines = [
      { name: null, memory: 4 * GB, disk: [18 * GB, 80 * GB], processor: 0.05 },
      { name: "fra-1", most: 4, ports: "50001-50004", memory: 16 * GB, disk: [41 * GB, 160 * GB], came: { of: 50, websocket: 2, warns: false } },
      { name: "nyc-1", most: 4, ports: "50001-50004", memory: 16 * GB, disk: [38 * GB, 160 * GB], came: { of: 50, websocket: 34, warns: true } },
    ];
    this.players = new Map();
    // Who was deleted: their number, when, and how many entries may still be about them.
    this.deleted = [[417, 2 * DAY, 0], [288, 9 * DAY, 2]].map(([id, ago, left]) => ({ id, asked: now - ago, left }));
    this.servers = [];
    // Those that have ended, which the charts still have.
    this.ended = [];
    this.crashes = [{ server: 38, at: now - 3 * HOUR - 11 * MINUTE, players: 7 }];
    this.events = [];
    this.lines = [];
    this.entries = new Map();
    this.sales = [];
    this.orders = [];
    this.made();
  }

  // ---- What there is at the start

  made() {
    const { d, now } = this;
    for (let i = 0; i < 420; i++) this.person(now - d.next() ** 2 * 60 * DAY);
    for (const [machine, ago] of [["fra-1", 9 * HOUR + 14 * MINUTE], ["fra-1", 5 * HOUR], ["nyc-1", 2 * HOUR + 52 * MINUTE], ["nyc-1", 38 * MINUTE]]) {
      this.serve(machine, now - ago, true);
    }
    const all = [...this.players.values()];
    const seats = this.servers.flatMap((server, i) => Array(AT_FIRST[i]).fill(server));
    for (const [i, server] of seats.entries()) this.seat(all[i], now - d.whole(1, 90) * MINUTE, server);
    const [cheat, rude] = all.slice(60, 62);
    cheat.ban = { until: null, told: "Cheating in ranked races.", note: "Third time. See the log of server 31.", made: now - 9 * DAY, address: null, address_until: null };
    rude.ban = { until: now + 2 * DAY + 5 * HOUR, told: "Be kind in chat. See you in three days.", note: "", made: now - 19 * HOUR, address: rude.address, address_until: now + 2 * DAY + 5 * HOUR };
    for (const one of all) this.saveOf(one);
    this.global();
    this.sold();
    this.past();
  }

  person(first) {
    const { d, now } = this;
    const id = (this.next.user += d.whole(1, 9));
    const name = `${d.of(WARM)}${d.next() < 0.5 ? "_" : ""}${d.of(NOUN)}${d.whole(2, 99)}`;
    const way = d.next();
    const last = first + (now - first) * d.next();
    const one = {
      id, name, display: d.next() < 0.3 ? d.of(NOUN) : name, first: Math.round(first), last: Math.round(last),
      address: `${d.of(["198.51.100", "203.0.113"])}.${d.whole(2, 250)}`,
      ways: [way < 0.5 ? "guest-key" : way < 0.72 ? "steam" : way < 0.88 ? "google" : "email"],
      played: d.whole(4, 2400) * 60, ban: null, now: null,
    };
    this.players.set(id, one);
    return one;
  }

  serve(machine, at, quiet = false) {
    const { d } = this;
    const id = ++this.next.server;
    const job = `${hex(d, 8)}-${hex(d, 4)}-4${hex(d, 3)}-a${hex(d, 3)}-${hex(d, 12)}`;
    const used = this.servers.filter((s) => s.machine === machine).map((s) => s.port);
    const port = [50001, 50002, 50003, 50004].find((port) => !used.includes(port));
    const server = { id, machine, at, job, port, most: this.most ?? 16, state: "Running", until: null };
    this.servers.push(server);
    if (!quiet) {
      this.happened(`Game server ${id} (${GAME}) started on ${machine}`);
      this.log("info", `machine ${machine}`, `started game server ${id}`);
      this.log("info", `server ${id}`, "Track loaded: 64 checkpoints, 22 coins", "Server.Track");
    }
    return server;
  }

  /** What the game has saved for a player, over as many older versions. */
  saveOf(one, older = this.d.whole(3, 7)) {
    const { d } = this;
    const kept = {
      coins: d.whole(40, 9000), level: d.whole(1, 60),
      cars: CARS.slice(0, d.whole(1, CARS.length)), equipped: "Hatchback", paint: d.of(PAINTS),
      stats: { races: d.whole(3, 900), wins: d.whole(0, 120), best_lap: Number((58 + d.next() * 30).toFixed(3)) },
    };
    kept.equipped = d.of(kept.cars);
    const end = Math.max(one.first, one.now ? this.now - d.whole(1, 9) * MINUTE : one.last);
    const apart = d.whole(20, 900) * MINUTE;
    for (let i = older; i >= 0; i--) {
      const was = { ...kept, coins: Math.max(0, kept.coins - i * d.whole(20, 300)), stats: { ...kept.stats, races: Math.max(0, kept.stats.races - i) } };
      this.write({ ordered: false, store: "PlayerSave", scope: "global", key: `Player_${one.id}` }, compact(i ? was : kept), Math.max(one.first, end - i * apart), { users: [one.id] });
    }
    this.write({ ordered: false, store: "Settings", scope: "global", key: `Player_${one.id}` }, compact({ music: d.next() < 0.7, camera: d.of(["Chase", "Bonnet"]), units: d.of(["km/h", "mph"]) }), Math.max(one.first, end - DAY), { users: [one.id] });
    this.write({ ordered: true, store: "Wins", scope: "global", key: String(one.id) }, String(kept.stats.wins), end);
  }

  global() {
    const { now } = this;
    this.write({ ordered: false, store: "Events", scope: "global", key: "weekend" }, compact({ title: "Double coins weekend", from: "2030-06-01", multiplier: 2, tracks: ["Harbour", "Cliffs"] }), now - 3 * DAY);
    this.write({ ordered: false, store: "Events", scope: "global", key: "featured-track" }, compact("Harbour"), now - 6 * HOUR);
    for (const track of ["Harbour", "Cliffs", "Old Town"]) {
      this.write({ ordered: false, store: "Records", scope: track, key: "fastest" }, compact({ player: [...this.players.values()][this.d.whole(0, 40)].name, seconds: Number((54 + this.d.next() * 8).toFixed(3)) }), now - this.d.whole(1, 90) * HOUR);
    }
  }

  sold() {
    const { d, now } = this;
    const all = [...this.players.values()];
    for (let i = 0; i < 260; i++) {
      const at = Math.round(now - (i < 9 ? d.next() * (now - new Date(now).setHours(0, 0, 0, 0)) : d.next() ** 1.4 * 45 * DAY));
      this.sell(all[d.whole(0, 200)], at, d.next() < 0.06);
    }
    this.sales.sort((a, b) => b.at - a.at);
    const order = (one, state, ago) => {
      const [item, robux, amount] = d.of(PRODUCTS);
      const id = hex(d, 12);
      this.orders.push({ state, at: now - ago, user: one.id, name: one.name, item, robux, amount, through: "Stripe", payment: `demo_${id}`, receipt: state === "paid" ? `demo_r_${id}` : null });
    };
    order(all[70], "paid", 26 * MINUTE);
    order(all[3], "waiting", 2 * MINUTE);
    order(all[90], "waiting", 31 * MINUTE);
  }

  sell(one, at, declined = false) {
    const { d } = this;
    const [item, robux, amount] = d.of(PRODUCTS);
    const id = hex(d, 12);
    const sale = {
      state: declined ? "declined" : "given", why: declined ? d.of(["The card was declined", "The player closed the payment page"]) : null,
      at, user: one.id, name: one.name, item, robux, amount, through: d.next() < 0.7 ? "Stripe" : "PayPal", payment: `demo_${id}`, receipt: declined ? null : `demo_r_${id}`,
    };
    this.sales.unshift(sale);
    return sale;
  }

  /** The log of the last hours. */
  past() {
    const { d, now } = this;
    const lines = [];
    for (let at = now - 7 * HOUR; at < now - 20_000; at += d.whole(4, 75) * 1000) {
      const there = this.servers.filter((s) => s.at < at);
      if (there.length) lines.push([at, ...this.chatter(d.of(there))]);
    }
    for (const { at, server, players } of this.crashes) {
      lines.push([at - 2000, "warning", `server ${server}`, "Infinite yield possible on 'Workspace.Track:WaitForChild(\"Lap\")'", "Server.Laps"]);
      lines.push([at, "error", "machine nyc-1", `game server ${server} ended by itself: it used more memory than it may, with ${players} players on it`, null]);
    }
    for (const server of this.servers) {
      lines.push([server.at, "info", `machine ${server.machine}`, `started game server ${server.id}`, null]);
      this.events.push({ at: server.at, words: `Game server ${server.id} (${GAME}) started on ${server.machine}` });
    }
    lines.sort((a, b) => a[0] - b[0]);
    for (const [at, level, writer, text, script] of lines) this.log(level, writer, text, script, at);
    for (const one of [...this.players.values()].filter((one) => one.now).sort((a, b) => a.now.at - b.now.at)) {
      this.events.push({ at: one.now.at, words: `${one.name} joined game server ${one.now.server}` });
    }
    this.events.sort((a, b) => a.at - b.at);
  }

  /** Something that a server writes as it runs: its level, who wrote it, the text and the script. */
  chatter(server) {
    const { d } = this;
    const here = this.on(server.id);
    const name = (here.length ? d.of(here) : d.of([...this.players.values()])).name;
    const writer = `server ${server.id}`;
    const n = d.next();
    if (n < 0.38) return ["info", writer, `${name} finished a lap in ${(58 + d.next() * 30).toFixed(3)} s`, "Server.Laps"];
    if (n < 0.58) return ["info", writer, `Saved ${name}: ${d.whole(40, 9000)} coins`, "Server.Saving"];
    if (n < 0.7) return ["info", writer, `Race ${d.whole(100, 999)} starts with ${d.whole(2, 8)} racers on ${d.of(["Harbour", "Cliffs", "Old Town"])}`, "Server.Races"];
    if (n < 0.92) return ["info", "coordinator", `${name} ${d.next() < 0.5 ? "joined" : "left"} game server ${server.id}`, null];
    if (n < 0.97) return ["warning", writer, `A save of ${name} took ${d.whole(900, 2400)} ms`, "Server.Saving"];
    return ["error", writer, "Server.Coins:41: attempt to index nil with 'Position'", "Server.Coins"];
  }

  // ---- What others do with it

  log(level, writer, text, script = null, at = this.now) {
    this.lines.push({ at: ++this.next.line, ms: Math.round(at), level, writer, script, text });
  }

  happened(words, bad) {
    this.events.push({ at: this.now, ...(bad ? { bad } : {}), words });
  }

  on(server) {
    return [...this.players.values()].filter((one) => one.now?.server === server);
  }

  open() {
    return this.servers.filter((s) => s.state === "Running" && this.on(s.id).length < s.most);
  }

  /** Gives a player a seat, on that server or one with room, or a new one if none has any;
   * `null` where there is no room. */
  seat(one, at = this.now, server = null) {
    const { d } = this;
    server ??= this.open().sort((a, b) => this.on(b.id).length - this.on(a.id).length)[d.next() < 0.6 ? 0 : 1] ?? this.open()[0];
    if (!server) {
      const machine = this.machines.find((m) => m.name && this.servers.filter((s) => s.machine === m.name).length < m.most);
      if (!machine) return null;
      server = this.serve(machine.name, this.now);
    }
    one.now = { server: server.id, at: Math.max(at, server.at + 1000), ping: d.whole(14, 95), websocket: d.next() < (server.machine === "nyc-1" ? 0.68 : 0.05) };
    return server;
  }

  leave(one) {
    if (!one.now) return;
    one.played += Math.max(0, Math.round((this.now - one.now.at) / 1000));
    one.last = this.now;
    one.now = null;
  }

  /** Deletes a player and what is saved of them; what they paid stays, without their name. */
  erase(one) {
    this.leave(one);
    this.players.delete(one.id);
    for (const [name, entry] of this.entries) {
      const about = entry.users;
      if ((about.length === 1 && about[0] === one.id) || entry.at.key === String(one.id)) this.entries.delete(name);
    }
    for (const sale of [...this.sales, ...this.orders]) if (sale.user === one.id) sale.name = null;
    this.deleted.unshift({ id: one.id, asked: this.now, left: 0 });
  }

  end(server) {
    for (const one of this.on(server.id)) this.leave(one);
    this.servers = this.servers.filter((s) => s !== server);
    this.ended.push({ ...server, end: this.now });
    this.happened(`Game server ${server.id} (${GAME}) stopped`);
    this.log("info", `machine ${server.machine}`, `game server ${server.id} exited`);
  }

  /** Every server of the game begins anew. */
  restart() {
    this.now = Date.now();
    for (const server of [...this.servers]) this.end(server);
    this.started = this.now;
    this.log("info", "coordinator", `${GAME} is running`);
    for (const machine of ["fra-1", "nyc-1"]) this.log("info", "coordinator", `${machine} joined the coordinator`);
  }

  name(at) {
    return compact([at.ordered, at.store, at.scope, at.key]);
  }

  write(at, value, saved = this.now, { users = null, here = false, removed = false } = {}) {
    const name = this.name(at);
    const entry = this.entries.get(name) ?? { at: { ordered: at.ordered, store: at.store, scope: at.scope, key: at.key }, users: users ?? [], versions: [] };
    entry.versions.unshift({ version: String(this.next.version++), value, saved: Math.round(saved), removed, here });
    if (at.ordered) entry.versions.length = 1;
    this.entries.set(name, entry);
    return entry;
  }

  /** How many play at a time of day, more or less. */
  wanted(at) {
    const hour = new Date(at).getHours() + new Date(at).getMinutes() / 60;
    return Math.round(30 + 12 * Math.cos(((hour - 19) / 24) * 2 * Math.PI) + 12 * (wave(5, at / (40 * MINUTE)) - 0.5));
  }

  playing() {
    return [...this.players.values()].filter((one) => one.now);
  }

  /** The game goes on to the time it is. */
  goOn() {
    const { d } = this;
    const now = Date.now();
    // A page that was hidden for long goes on from now.
    const rounds = Math.min(20, Math.floor((now - this.now) / 2000));
    if (rounds < 1) return;
    for (let i = rounds - 1; i >= 0; i--) {
      this.now = now - i * 2000;
      for (const server of this.servers.filter((s) => s.until && s.until <= this.now)) this.end(server);
      for (const server of this.servers.filter((s) => s.state === "Draining" && !this.on(s.id).length)) this.end(server);
      const here = this.playing();
      const few = here.length < this.wanted(this.now);
      // After a restart those who played come back in a rush.
      const come = here.length < 20 ? 4 : d.next() < (few ? 0.28 : 0.1) ? 1 : 0;
      for (let n = 0; n < come; n++) {
        const away = [...this.players.values()].filter((one) => !one.now && !one.ban);
        const isNew = d.next() < 0.2 || !away.length;
        const one = isNew ? this.person(this.now) : d.of(away);
        if (isNew) this.saveOf(one, 0);
        const server = this.seat(one);
        if (server) {
          this.happened(`${one.name} joined game server ${server.id}`);
          this.log("info", "coordinator", `${one.name} joined game server ${server.id}`);
        }
      }
      if (here.length && d.next() < (few ? 0.08 : 0.2)) {
        const one = d.of(here);
        this.log("info", "coordinator", `${one.name} left game server ${one.now.server}`);
        this.leave(one);
      }
      const running = this.servers.filter((s) => s.state === "Running" && this.on(s.id).length);
      if (running.length && d.next() < 0.4) this.log(...this.chatter(d.of(running)));
      if (here.length && d.next() < 0.01) {
        const sale = this.sell(d.of(here), this.now);
        this.log("info", "coordinator", `${sale.name} bought ${sale.item} for ${sale.amount}`);
      }
      if (here.length && d.next() < 0.15) this.autosave(d.of(here));
      for (const one of here) if (one.now) one.now.ping = Math.min(180, Math.max(9, one.now.ping + d.whole(-3, 3)));
    }
    if (this.events.length > 400) this.events.splice(0, 200);
    if (this.lines.length > 8000) this.lines.splice(0, 2000);
  }

  /** The game saves for one who plays. */
  autosave(one) {
    const entry = this.entries.get(this.name({ ordered: false, store: "PlayerSave", scope: "global", key: `Player_${one.id}` }));
    if (!entry || entry.versions[0].removed) return;
    let kept;
    try {
      kept = JSON.parse(entry.versions[0].value);
    } catch {
      return;
    }
    if (typeof kept?.coins !== "number") return;
    this.write(entry.at, compact({ ...kept, coins: kept.coins + this.d.whole(5, 60) }));
  }

  // ---- What is measured

  /** How many played at a time, which comes to how many play now over the last two hours. */
  toNow(was, now, at) {
    const near = Math.max(0, 1 - (this.now - at) / (2 * HOUR));
    return Math.round(was(at) + (now - was(this.now)) * near);
  }

  load(server, at = this.now) {
    const players = this.toNow((at) => 4 + 9 * wave(server.id, at / (50 * MINUTE)), this.on(server.id).length, at);
    const busy = wave(server.id + 100, at / (7 * MINUTE));
    return {
      players, processor: 0.03 + players * 0.006 + busy * 0.03, memory: 230 * MB + players * 9 * MB + busy * 24 * MB,
      received: 2500 + players * 3800 * (0.8 + busy * 0.4), sent: 9000 + players * 27_000 * (0.8 + busy * 0.4),
      steps: busy > 0.94 ? 57 : 60, slowest: 3.5 + players * 0.25 + busy * 4,
    };
  }

  /** Those servers that ran at a time, of a machine or of all. Before those of now there
   * were others like them. */
  ran(at, machine = null) {
    const all = [...this.servers, ...this.ended.filter((s) => s.end > at)].filter((s) => s.at <= at);
    const before = at < this.now ? BEFORE : [];
    return this.machines.flatMap(({ name }) => {
      if (!name || (machine && name !== machine)) return [];
      const own = all.filter((s) => s.machine === name);
      return own.length ? own : before.filter((s) => s.machine === name);
    });
  }

  machineLoad(machine, at = this.now) {
    const base = { processor: 0.04 + 0.03 * wave(machine.memory % 97, at / (9 * MINUTE)), memory: machine.name ? 1.9 * GB : 0.9 * GB, received: 4000, sent: 9000 };
    if (!machine.name) return { ...base, players: null, steps: null, slowest: null };
    for (const server of this.ran(at, machine.name)) {
      const load = this.load(server, at);
      for (const figure of ["processor", "memory", "received", "sent"]) base[figure] += load[figure];
    }
    return { ...base, players: null, steps: null, slowest: null };
  }
}
