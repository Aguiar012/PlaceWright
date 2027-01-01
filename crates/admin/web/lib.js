// What every screen is made with. Nothing here, and nothing in a screen, writes markup: a
// name, a line of a log or a saved value may be anything a player typed, so every text
// becomes a text node. A test in src/page.rs looks for what would do otherwise.

/** An element: `el("td", { class: "right" }, "12", child)`. A prop that is a function is
 * an event's, by its name; `null`, `undefined` and `false` are left out. */
export function el(tag, props, ...children) {
  return fill(document.createElement(tag), props, children);
}

function fill(made, props, children) {
  for (const [name, value] of Object.entries(props ?? {})) {
    if (value === null || value === undefined || value === false) continue;
    if (typeof value === "function") made.addEventListener(name, value);
    else if (name === "value") made.value = value;
    else made.setAttribute(name, value === true ? "" : value);
  }
  put(made, ...children);
  return made;
}

/** Puts these in an element, in place of what was there. */
export function put(into, ...children) {
  into.replaceChildren(...children.flat(Infinity).filter((c) => c !== null && c !== undefined && c !== false));
}

/** An element of an SVG drawing, as `el` makes one. */
export function svg(tag, props, ...children) {
  return fill(document.createElementNS("http://www.w3.org/2000/svg", tag), props, children);
}

// ---- Asking the server

/** Why the server did not do something, in words to show. */
export class Refused extends Error {
  constructor(status, words, given) {
    super(words);
    this.status = status;
    /** All of what the server answered. */
    this.given = given;
  }
}

let signedOut = () => {};
/** What is done when the server says nobody is signed in. */
export function onSignedOut(then) {
  signedOut = then;
}

// Whether the admin did something since the server was last asked. What the page asks by
// itself does not keep a session from ending.
let active = true;
for (const what of ["pointerdown", "keydown", "wheel", "touchstart"]) {
  addEventListener(what, () => (active = true), { capture: true, passive: true });
}

// A new password ends the session that what is on its way was asked in, and begins another.
// So a refusal of that, when something was done meanwhile, does not mean that nobody is signed in.
let doing = 0;
let done = 0;

async function request(path, options, byItself) {
  const before = done;
  const headers = { ...options.headers };
  if (byItself && !active) headers["X-By-Itself"] = "1";
  else active = false;
  let answer;
  try {
    answer = await fetch(`/v1/admin/${path}`, { ...options, headers, credentials: "same-origin" });
  } catch {
    throw new Refused(0, "The server does not answer.");
  }
  const given = await answer.json().catch(() => null);
  if (answer.ok) return given;
  const refused = new Refused(answer.status, given?.error ?? `The server answered ${answer.status}.`, given);
  if (answer.status === 401 && !(byItself && (doing || before !== done))) signedOut(refused);
  throw refused;
}

/** Reads `/v1/admin/<path>`. */
export const read = (path, byItself = false) => request(path, { method: "GET" }, byItself);

/** Has the server do something: `await send("access/limits", { tries: 5 })`. */
export async function send(path, body = {}) {
  doing += 1;
  try {
    return await request(path, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) }, false);
  } finally {
    doing -= 1;
    done += 1;
  }
}

/** A path and what it asks for: `asking("data/of", { user: 12 })`. What is `null` or
 * `undefined` is left out. */
export function asking(path, fields) {
  const given = Object.entries(fields).filter(([, value]) => value !== null && value !== undefined);
  return `${path}?${new URLSearchParams(given)}`;
}

/** Reads a path now and every 2 seconds, while the page shows, and gives each answer to
 * `show`, and each refusal to `failed`. A path may be a function, and nothing is read while
 * that gives `null`. Returns what stops it, whose `now` reads at once. */
export function watch(path, show, failed = () => {}, every = 2000) {
  let stopped = false;
  let timer = null;
  let asking = false;
  let sooner = false;
  const ask = async () => {
    if (stopped) return;
    if (asking) {
      sooner = true;
      return;
    }
    asking = true;
    clearTimeout(timer);
    try {
      const at = typeof path === "function" ? path() : path;
      const given = at === null ? null : await read(at, true);
      if (!stopped && at !== null) show(given);
    } catch (error) {
      if (!stopped) failed(error);
      if (!(error instanceof Refused)) console.error(error);
    }
    asking = false;
    if (sooner) {
      sooner = false;
      return ask();
    }
    if (!stopped && !document.hidden) timer = setTimeout(ask, every);
  };
  const seen = () => {
    if (document.hidden) clearTimeout(timer);
    else ask();
  };
  document.addEventListener("visibilitychange", seen);
  ask();
  const stop = () => {
    stopped = true;
    clearTimeout(timer);
    document.removeEventListener("visibilitychange", seen);
  };
  stop.now = ask;
  return stop;
}

// ---- What a screen is made of

/** A button: `button("Save", save, "primary")`. Its kinds are primary, danger and
 * quiet-danger. While `act` is at work it cannot be pressed again. */
export function button(words, act, kind = "") {
  const made = el("button", { type: "button", class: `button ${kind}` }, words);
  made.addEventListener("click", () => busy(made, act));
  return made;
}

/** Runs `act` with a button held. */
export async function busy(held, act) {
  if (held.disabled) return;
  held.disabled = true;
  try {
    await act();
  } catch (error) {
    if (!(error instanceof Refused)) throw error;
    toast(error.message, "bad");
  } finally {
    held.disabled = false;
  }
}

/** A mark of a word or two: good, warn, bad or none. */
export const chip = (words, kind = "") => el("span", { class: `chip ${kind}` }, words);

/** A card with a heading, and what may stand at its right. */
export const card = (title, beside, ...children) =>
  el("section", { class: "card" }, el("div", { class: "card-head" }, el("h2", {}, title), beside), ...children);

export const row = (...cards) => el("div", { class: "row" }, ...cards);

let fields = 0;
/** A box with its name above it, and a note under it. Its props are the box's. */
export function field(name, box, note) {
  box.id ||= `field-${++fields}`;
  const under = note && el("span", { class: "note", id: `${box.id}-note` }, note);
  if (under) box.setAttribute("aria-describedby", under.id);
  return el("div", { class: "field" }, el("label", { for: box.id }, name), box, under);
}

/** A list to choose from: `choices` are `[value, words]`, and `now` is among them even if
 * it is none of those. */
export function select(choices, now, wordsOf = String) {
  const all = choices.some(([value]) => value === now) ? choices : [...choices, [now, wordsOf(now)]];
  const made = el("select", {}, all.map(([value, words]) => el("option", { value }, words)));
  made.value = now;
  return made;
}

/** Puts a text or an element in a place that is drawn again and again, if it is not there. */
export function set(into, value) {
  if (value instanceof Node ? into.childNodes.length === 1 && into.firstChild === value : into.childElementCount === 0 && into.textContent === String(value ?? "")) return;
  put(into, value);
}

/** Facts of one thing, each with its name: `facts.fill([["Place", "Track"]])`. Those that are
 * `null` are left out. */
export function facts() {
  const made = el("dl", { class: "facts" });
  made.fill = (given) => {
    const pairs = given.filter(([, value]) => value !== null && value !== undefined);
    while (made.children.length > pairs.length * 2) made.lastChild.remove();
    while (made.children.length < pairs.length * 2) made.append(el("dt"), el("dd"));
    pairs.forEach(([name, value], i) => {
      set(made.children[i * 2], name);
      set(made.children[i * 2 + 1], value);
    });
  };
  return made;
}

/** A link that looks like a button: `linked("Log", "log")` leads to the screen. */
export const linked = (words, screen) => el("a", { class: "button", href: `#${screen}` }, words);

/** Buttons of which one is pressed: `choices` are `[value, words]`, and `then` is given the
 * value of the one pressed. */
export function segments(name, choices, now, then) {
  const press = (made, value) => {
    for (const other of made.parentElement.children) other.setAttribute("aria-pressed", String(other === made));
    then(value);
  };
  return el("div", { class: "segments", role: "group", "aria-label": name }, choices.map(([value, words]) => {
    const made = el("button", { type: "button", "aria-pressed": String(value === now), click: () => press(made, value) }, words);
    return made;
  }));
}

/** Runs `act` once nothing was typed in a box for a moment, or at once on Enter. */
export function typed(box, act) {
  let timer;
  const now = () => {
    clearTimeout(timer);
    act();
  };
  box.addEventListener("input", () => {
    clearTimeout(timer);
    timer = setTimeout(now, 300);
  });
  box.addEventListener("keydown", (event) => event.key === "Enter" && now());
  return box;
}

/** A table. `columns` are `{ name, width, right }`, widths in percent; `least` is the
 * narrowest it is drawn, in pixels, before it scrolls. `table.fill(rows)` gives it its
 * rows, each a list of texts or elements; one with a `chosen` that is true is marked. Past
 * `most` rows the rest wait for a button. What is the same as before is left alone, so that a
 * button in a row can be pressed while the table is filled again and again. */
export function table(columns, { least = 640, most = 10, none = "Nothing yet." } = {}) {
  const sized = (c) => {
    const made = el("th", { scope: "col", class: c.right && "right" }, c.name);
    made.style.width = `${c.width}%`;
    return made;
  };
  const body = el("tbody");
  const drawn = el("table", {}, el("thead", {}, el("tr", {}, columns.map(sized))), body);
  drawn.style.minWidth = `${least}px`;
  const more = el("button", { type: "button", class: "link-button", hidden: true });
  const empty = el("p", { class: "soft" }, none);
  const made = el("div", {}, el("div", { class: "scroll" }, drawn), empty, more);
  let rows = [];
  let all = false;
  const draw = () => {
    const shown = all ? rows : rows.slice(0, most);
    while (body.rows.length > shown.length) body.lastChild.remove();
    while (body.rows.length < shown.length) {
      body.append(el("tr", {}, columns.map((c, i) => el(i ? "td" : "th", { scope: i ? null : "row", class: c.right && "right" }))));
    }
    shown.forEach((cells, at) => {
      const line = body.rows[at];
      line.classList.toggle("chosen", cells.chosen === true);
      cells.forEach((value, i) => set(line.cells[i], value));
    });
    drawn.hidden = !rows.length;
    empty.hidden = rows.length > 0;
    more.hidden = all || rows.length <= most;
    put(more, `Show all ${rows.length}`);
  };
  more.addEventListener("click", () => {
    all = true;
    draw();
  });
  made.fill = (given) => {
    rows = given;
    draw();
  };
  return made;
}

/** Shows words at the top of the screen for a while: what was done, or `bad` why not. */
export function toast(words, kind = "") {
  const main = document.querySelector("main");
  if (!main) return;
  main.querySelector(":scope > .toast")?.remove();
  const made = el("div", { class: `toast ${kind}`, role: kind === "bad" ? "alert" : "status" }, words);
  main.firstElementChild ? main.firstElementChild.after(made) : main.append(made);
  made.scrollIntoView({ block: "nearest" });
  setTimeout(() => made.remove(), kind === "bad" ? 12_000 : 6000);
}

/** Asks in a dialog, and does it. `inside` are its boxes; `act` does the work, and while it
 * is refused the dialog stays, with the words. Gives whether it was done. */
export function dialog({ title, words, inside = [], action, kind = "primary" }, act) {
  return new Promise((done) => {
    const fault = el("p", { class: "fault", role: "alert", hidden: true });
    const go = el("button", { type: "submit", class: `button ${kind}` }, action);
    const cancel = el("button", { type: "button", class: "button", click: () => over.close() }, "Cancel");
    let did = false;
    const submit = async (event) => {
      event.preventDefault();
      if (go.disabled) return;
      go.disabled = true;
      try {
        await act();
        did = true;
        over.close();
      } catch (error) {
        put(fault, error.message);
        fault.hidden = false;
        if (error.status === 401) over.close();
        if (!(error instanceof Refused)) console.error(error);
      } finally {
        go.disabled = false;
      }
    };
    const form = el("form", { method: "post", submit },
      el("h2", { id: "dialog-title" }, title), words && el("p", {}, words), ...inside, fault,
      el("div", { class: "actions" }, cancel, go));
    const over = el("dialog", { "aria-labelledby": "dialog-title" }, form);
    over.addEventListener("close", () => {
      over.remove();
      done(did);
    });
    document.body.append(over);
    over.showModal();
  });
}

/** Asks for the password again, and gives it to `act`, which sends it with what it does:
 * `askPassword({ title, words, action }, (password) => send(path, { password }))`. */
export function askPassword(about, act) {
  const box = el("input", { type: "password", autocomplete: "current-password", required: true, autofocus: true });
  return dialog({ ...about, inside: [...(about.inside ?? []), field("Your password", box)] }, async () => {
    try {
      await act(box.value);
    } catch (error) {
      box.select();
      throw error;
    }
  });
}

/** What a screen shows until it is built. */
export const notBuilt = (root) =>
  root.append(el("section", { class: "card" }, el("p", { class: "soft" }, "This screen is not built yet.")));

// ---- Words

const clock = new Intl.DateTimeFormat("en-GB", { hour: "2-digit", minute: "2-digit" });
const date = new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "short" });

/** A time in milliseconds, as `Today 14:02`, `Yesterday 22:10` or `30 Dec 18:20`. */
export function when(ms) {
  const at = new Date(ms);
  const day = (back) => {
    const d = new Date();
    d.setDate(d.getDate() - back);
    return d.toDateString();
  };
  const named = at.toDateString() === day(0) ? "Today" : at.toDateString() === day(1) ? "Yesterday" : date.format(at);
  return `${named} ${clock.format(at)}`;
}

/** So many of something: `3 players`. */
export const plural = (n, word) => `${n} ${word}${n === 1 ? "" : "s"}`;

/** A time of so many seconds, in its two largest parts: `4 days 6 hours`. */
export function lasting(seconds) {
  const minutes = Math.floor(seconds / 60);
  const [days, hours, left] = [Math.floor(minutes / 1440), Math.floor(minutes / 60) % 24, minutes % 60];
  if (days) return hours ? `${plural(days, "day")} ${plural(hours, "hour")}` : plural(days, "day");
  if (hours) return left ? `${plural(hours, "hour")} ${plural(left, "minute")}` : plural(hours, "hour");
  return minutes ? plural(minutes, "minute") : "less than a minute";
}

/** A time of so many seconds, in short: `2 h 14 min`. */
export function brief(seconds) {
  const minutes = Math.floor(seconds / 60);
  const [days, hours, left] = [Math.floor(minutes / 1440), Math.floor(minutes / 60) % 24, minutes % 60];
  if (days) return hours ? `${days} d ${hours} h` : `${days} d`;
  if (hours) return left ? `${hours} h ${left} min` : `${hours} h`;
  return minutes ? `${minutes} min` : `${Math.floor(seconds)} s`;
}

/** A count, as `1,284`. */
export const number = (n) => n.toLocaleString("en-GB");

/** Bytes, as `412 MB`, `2.1 GB` or `3.6 TB`. */
export function bytes(n) {
  const gigabytes = n / 2 ** 30;
  if (gigabytes >= 1000) return `${(gigabytes / 1024).toFixed(1)} TB`;
  if (gigabytes >= 1) return `${gigabytes.toFixed(gigabytes < 10 ? 1 : 0)} GB`;
  return `${Math.round(n / 2 ** 20)} MB`;
}

/** When the day began here, in milliseconds. */
export const midnight = () => new Date().setHours(0, 0, 0, 0);

/** How long ago a time in milliseconds was, in short: `5 h ago`. */
export function ago(ms) {
  const minutes = Math.floor((Date.now() - ms) / 60_000);
  if (minutes < 1) return "Just now";
  if (minutes < 60) return `${minutes} min ago`;
  return minutes < 2880 ? `${Math.floor(minutes / 60)} h ago` : `${Math.floor(minutes / 1440)} days ago`;
}
