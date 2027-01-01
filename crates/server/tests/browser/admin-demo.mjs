// The demo of the admin panel that the documentation site has (scripts/admin-demo.sh). First
// what it answers is compared with what a real panel does, so that the two cannot drift. Then
// its page is driven over Chrome's DevTools protocol, served as plain files, at a computer's
// and a phone's width: every screen, and what an admin does on each.
//
// Usage: node admin-demo.mjs <panel url> <chrome> <work folder> <name> <password> <demo folder> [<width>]
//
// With `-` for the panel only the page is driven, which needs no server, and with a
// width only at that one.
// Writes `ADMIN <text>` lines as it goes, and a last `ADMIN-DONE <json>`.
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { extname, join } from "node:path";
import { pathToFileURL } from "node:url";
import { drive, sleep } from "./driver.mjs";

const [url, chrome, workDir, name, password, folder, only] = process.argv.slice(2);
const TABS = ["overview", "servers", "players", "performance", "log", "purchases", "data", "settings", "access"];
const quoted = (text) => JSON.stringify(text);

// ---- What is answered

/** How two answers differ in shape, `null` being like anything. */
function differences(real, demo, at = "") {
  if (real === null || demo === null) return [];
  const kind = (value) => (Array.isArray(value) ? "array" : typeof value);
  if (kind(real) !== kind(demo)) return [`${at}: ${kind(real)} in the panel, ${kind(demo)} in the demo`];
  if (kind(real) === "array") {
    if (!real.length || !demo.length) return [];
    // Each of the demo's is like one of the panel's.
    const all = demo.map((one) => real.map((other) => differences(other, one, `${at}[]`)).sort((a, b) => a.length - b.length)[0]);
    return all.sort((a, b) => b.length - a.length)[0];
  }
  if (kind(real) !== "object") return [];
  // What is kept by user is alike whoever they are.
  if ([real, demo].every((of) => Object.keys(of).every((key) => /^\d+$/.test(key)))) return differences(Object.values(real), Object.values(demo), at);
  const names = new Set([...Object.keys(real), ...Object.keys(demo)]);
  return [...names].flatMap((key) => {
    if (!(key in demo)) return [`${at}.${key}: not in the demo`];
    if (!(key in real)) return [`${at}.${key}: only in the demo`];
    return differences(real[key], demo[key], `${at}.${key}`);
  });
}

async function compare(say) {
  const { Server } = await import(pathToFileURL(join(folder, "demo/server.js")));
  const demo = new Server();
  let cookie = "";
  const real = async (method, path, query, body) => {
    const answer = await fetch(`${url}/v1/admin/${path}?${new URLSearchParams(query)}`, {
      method,
      headers: { Cookie: cookie, Origin: url, "Content-Type": "application/json" },
      body: body && JSON.stringify(body),
    });
    cookie = answer.headers.get("set-cookie")?.split(";")[0] ?? cookie;
    return [answer.status, await answer.json()];
  };
  const made = async (method, path, query, body) => {
    const [status, answer] = demo.ask(method, path, query, body);
    return [status, JSON.parse(JSON.stringify(answer))];
  };
  const wrong = [];
  // Asks both, each with what is its own, and gives both answers.
  const both = async (method, path, ofReal = {}, ofDemo = ofReal) => {
    const given = (what) => (method === "GET" ? [Object.fromEntries(Object.entries(what).map(([k, v]) => [k, String(v)]))] : [{}, what]);
    const [one, other] = [await real(method, path, ...given(ofReal)), await made(method, path, ...given(ofDemo))];
    if (one[0] !== other[0]) wrong.push(`${method} ${path}: ${one[0]} ${quoted(one[1])} and ${other[0]} ${quoted(other[1])}`);
    else wrong.push(...differences(one[1], other[1]).map((what) => `${method} ${path} ${what}`));
    if (one[0] !== 200 && method === "GET" && demo.isIn) throw new Error(`the panel refused ${path}: ${quoted(one[1])}; ${wrong.join("; ")}`);
    return [one[1], other[1]];
  };

  await both("GET", "front");
  await both("GET", "who");
  await both("POST", "sign-in", { name, password: "not this one" });
  await both("POST", "sign-in", { name, password }, demo.login);
  for (const path of ["who", "game", "performance", "data", "settings", "restart", "access"]) await both("GET", path);
  await both("GET", "overview", { from: Date.now() - 86_400_000 });
  await both("GET", "performance/charts", { hours: 24, of: "machines" });
  await both("GET", "servers");
  const lists = await both("GET", "players/now", { from: 0 });
  const users = lists.map((list) => list.players.map((one) => one.id));
  const day = { from: 0 };
  const [ways, known] = [users.map((ids) => ({ users: ids.slice(0, 3).join() })), users.map(([user]) => ({ user }))];
  await both("GET", "players/ways", ...ways);
  await both("GET", "players/everyone", day);
  await both("GET", "players/one", ...known);
  const ban = { hours: 1, told: "Be kind", note: "", address: false };
  // A player of each who is not playing: the panel's has eight users, of whom six are in.
  const away = [{ user: 7 }, { user: [...demo.game.players.values()].find((one) => !users[1].includes(one.id)).id }];
  await both("POST", "players/ban", ...away.map((who) => ({ ...ban, ...who })));
  await both("GET", "players/banned", day);
  await both("POST", "players/lift", ...away);
  const gone = away.map((who, i) => ({ ...who, ...(i ? {} : { user: 8 }), password: i ? demo.login.password : password }));
  await both("POST", "players/delete", ...gone);
  await both("GET", "players/deleted");
  await both("POST", "announce", { text: "Hello" });
  await both("GET", "log", { file: "game" });
  await both("GET", "purchases");
  await both("GET", "purchases/orders");
  await both("GET", "purchases/totals");

  // Who has saved something, what, and its versions.
  await both("GET", "data/people", { text: "" });
  await both("GET", "data/playing", ...ways);
  const owners = [{ user: 5 }, known[1]];
  const entries = (await both("GET", "data/of", ...owners)).map((of) => of.entries[0]);
  const at = entries.map((entry) => entry.at);
  await both("GET", "data/stores", { ordered: false });
  await both("GET", "data/keys", ...at.map(({ store, scope }) => ({ store, scope })));
  const latest = (await both("GET", "data/entry", ...at)).map((entry) => entry.latest.version);
  await both("GET", "data/versions", ...at.map((entry, i) => ({ ...entry, before: latest[i] })));
  await both("GET", "data/version", ...at.map((entry, i) => ({ ...entry, version: latest[i] })));
  const erased = [{ ...at[0], key: "Player_4" }, at[1]];
  await both("POST", "data/erase", ...erased.map((entry, i) => ({ at: entry, password: i ? demo.login.password : password })));
  await both("POST", "sign-out");
  if (wrong.length) throw new Error(`the demo is not as the panel is:\n  ${wrong.join("\n  ")}`);
  say("the demo answers as the panel does");
}

// ---- The page

const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".png": "image/png", ".woff2": "font/woff2" };

/** Serves the demo at `/admin-demo/`, as the documentation site does, and notes what is asked
 * of it that it has not. */
function serve(missing) {
  const server = createServer(async ({ url: path }, answer) => {
    const file = new URL(path, "http://demo").pathname.replace(/^\/admin-demo\/$/, "/admin-demo/index.html");
    try {
      if (!file.startsWith("/admin-demo/")) throw new Error("elsewhere");
      const body = await readFile(join(folder, file.slice("/admin-demo/".length)));
      answer.writeHead(200, { "Content-Type": TYPES[extname(file)] ?? "application/octet-stream" }).end(body);
    } catch {
      missing.push(path);
      answer.writeHead(404).end();
    }
  });
  return new Promise((ok) => server.listen(0, "127.0.0.1", () => ok(server)));
}

async function play({ page, evaluate, say, result, errors }) {
  const { writeFileSync } = await import("node:fs");
  if (url !== "-") await compare(say);
  const missing = [];
  const server = await serve(missing);
  server.unref();
  const address = `http://127.0.0.1:${server.address().port}/admin-demo/`;

  const picture = async (file) => {
    await evaluate("document.fonts.ready.then(() => 0)");
    await sleep(150);
    const { data } = await page("Page.captureScreenshot", { format: "png", captureBeyondViewport: true });
    writeFileSync(`${workDir}/${file}.png`, Buffer.from(data, "base64"));
  };
  const until = async (what, expression) => {
    const began = Date.now();
    while (!(await evaluate(`Boolean(${expression})`).catch(() => false))) {
      if (Date.now() - began > 15_000) {
        await picture("gave-up");
        throw new Error(`gave up waiting for ${what}`);
      }
      await sleep(30);
    }
    say(what);
  };
  const press = async (at) => {
    await until(`to press ${at.slice(0, 110)}`, `${at} && !${at}.disabled`);
    await evaluate(`${at}.click()`);
  };
  const button = (words, within = "main") => `[...document.querySelectorAll(${quoted(`${within} button`)})].find((b) => b.textContent === ${quoted(words)} && !b.closest("[hidden]"))`;
  const shows = (words, within = "main") => `document.querySelector(${quoted(within)})?.textContent.includes(${quoted(words)})`;
  const id = (of) => `document.getElementById(${quoted(of)})`;
  const box = (label) => `document.getElementById([...document.querySelectorAll("dialog label")].find((l) => l.textContent === ${quoted(label)}).htmlFor)`;
  const type = async (at, text) => {
    await evaluate(`(() => { const box = ${at}; box.focus(); box.select(); })()`);
    await page("Input.insertText", { text });
  };
  const fits = (what) => until(`${what} within the width`, "document.documentElement.scrollWidth <= innerWidth");
  const go = async (tab) => {
    await press(`document.querySelector('nav a[href="#${tab}"]')`);
    await until(tab, `document.querySelector("nav a[aria-current]")?.hash === "#${tab}" && document.querySelector("main h1").textContent === document.querySelector("nav a[aria-current]").textContent`);
  };
  const confirm = async (action, said) => {
    await press(button(action, "dialog"));
    await until(said, `!document.querySelector("dialog") && ${shows(said, ".toast")}`);
  };
  // The demo has written the password in, so there is only the button to press.
  const again = async () => {
    await until("the password there already", `document.querySelector("dialog[open] input[type=password]")?.value`);
    await press(`document.querySelector("dialog button[type=submit]")`);
    await until("the dialog gone", `!document.querySelector("dialog")`);
  };

  for (const [width, height] of [[1360, 900], [390, 844]]) {
    if (only && width !== Number(only)) continue;
    await page("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: width < 500 });
    await page("Page.navigate", { url: `${address}?${width}` });
    await until(`the sign-in filled in at ${width}`, `${id("user")}?.value && ${id("pass")}?.value`);
    await until("the game's icon in the tab", `document.querySelector('link[rel="icon"]').href.endsWith("/admin-demo/icon.png") && document.querySelector("img.icon").naturalWidth > 0`);
    await until("that it is a demo", shows("This is a demo.", ".demo-note"));
    await fits("the sign-in");
    await picture(`sign-in-${width}`);
    await press(button("Sign in", "body"));
    await until("signed in", shows("You are managing the game", "body"));
    for (const tab of TABS) {
      await go(tab);
      await sleep(600);
      await until(`${tab} without a fault`, `![...document.querySelectorAll("main .fault")].some((f) => !f.hidden && f.textContent)`);
      await fits(tab);
      await picture(`${tab}-${width}`);
    }

    await go("overview");
    await press(button("Announce to players"));
    await type(box("What they read"), "Back at nine");
    await confirm("Announce", "Shown on ");

    await go("players");
    const first = `document.querySelector("main table tbody button")`;
    await press(first);
    await until("a player chosen", `document.querySelector("#player h2")`);
    await press(button("Kick", "#player"));
    await confirm("Kick player", "was disconnected.");
    await until("they are out", shows("Not playing", "#player"));
    await press(button("Ban", "#player"));
    await type(box("What they are told"), "Be kind");
    await confirm("Ban player", "is banned");
    await press(button("Banned"));
    await until("them among the banned", shows("Be kind", "table"));
    await press(button("Lift the ban", "#player"));
    await confirm("Lift the ban", "may join again.");
    await press(button("Delete account", "#player"));
    await type(box("Your password"), "only-a-demonstration");
    await confirm("Delete the account", "was deleted.");
    await until("nothing more of them", shows("There is no player with that id.", "#player"));
    await press(button("Deleted"));
    await until("them among the deleted", shows("Being erased", "table"));
    await picture(`deleted-${width}`);

    await go("servers");
    await press(button("Start a server"));
    await confirm("Start", "is running.");
    await until("nobody on it", shows("Nobody", "#server"));
    await press(button("Stop now", "#server"));
    await confirm("Stop the server", "is stopping.");
    await press(`document.querySelector("main tbody tr .opens")`);
    await press(button("Drain", "#server"));
    await confirm("Drain", "takes no more players.");
    await until("it drains", shows("Draining", "#server"));

    await go("data");
    await press(`document.querySelector(".pick")`);
    await press(button("Edit"));
    await until("the editor", id("value"));
    await type(id("value"), `{ "coins": 424242 }`);
    await press(`(${button("Kick and save")} ?? ${button("Save")})`);
    await again();
    await until("the new value", shows("424242", "pre.value"));
    await picture(`edited-${width}`);

    await go("settings");
    await until("the settings", id("set-max-players"));
    await type(id("set-max-players"), "29");
    await press(button("Save"));
    await until("saved", `document.querySelector(".unsaved").hidden && ${id("set-max-players")}.value === "29"`);
    await press(id("set-chat"));
    await press(button("Save"));
    await until("what waits for a restart", `document.querySelector(".unsaved").innerText.includes("waits for a restart")`);
    await press(button("Restart game"));
    await again();
    await until("the game started again", shows("The game has restarted.", "body"));
    await until("nothing waits", `document.querySelector(".unsaved").hidden`);

    await go("access");
    await until("what was done", `${shows("What was done")} && ${shows("Deleted the account of user")}`);
    await type(id("new-password"), "another password");
    await until("the password there already", `${id("password-now")}.value`);
    await press(button("Change"));
    await until("the change", shows("Changed. Every other session is signed out.", "body"));
    await press(id("sign-out"));
    await until("the new password filled in", `${id("pass")}?.value === "another password"`);
    await press(button("Sign in", "body"));
    await until("signed in again", shows("You are managing the game", "body"));
    await press(id("start-over"));
    await until("the demo begun again", `${id("pass")}?.value && ${id("pass")}.value !== "another password"`);
  }
  if (missing.length) throw new Error(`asked for and not there: ${missing.join(" ")}`);
  if (errors.length) throw new Error(errors.join(" | "));
  result.played = true;
}

await drive("ADMIN", chrome, workDir, play);
