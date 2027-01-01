// The sign-in, and what stands round every screen. The screens are in screens/.
import { chip, el, field, lasting, onSignedOut, put, read, send, svg, watch } from "./lib.js";
import overview from "./screens/overview.js";
import servers from "./screens/servers.js";
import players from "./screens/players.js";
import performance from "./screens/performance.js";
import log from "./screens/log.js";
import purchases from "./screens/purchases.js";
import data from "./screens/data.js";
import settings from "./screens/settings.js";
import access from "./screens/access.js";

// Each screen's name in the address, and the screen: its `title`, the line `under` it, and
// `show(root, page)`, which fills `root`. `page` has `watch`, as lib.js has it, which ends
// with the screen; `head`, where a screen's own buttons go; `under(words)`, which changes the
// line under its title; `at`, what of it the address names after a `/`, as 12 in `#servers/12`;
// `goes(at)`, which changes that without showing the screen again; and `renamed(name)`.
const SCREENS = { overview, servers, players, performance, log, purchases, data, settings, access };

const root = document.getElementById("page");
let front = { name: "", address: "", icon: null };
// What ends with what is shown now.
let ends = [];

function clear() {
  for (const end of ends.splice(0)) end();
  for (const over of document.querySelectorAll("dialog")) over.close();
}

const brand = () =>
  el("div", { class: "brand" },
    svg("svg", { viewBox: "14 2 74 98", width: 20, height: 26, "aria-hidden": "true" },
      svg("path", { fill: "#00efd0", d: "M23 24 62 5 80 15 40 34Z" }),
      svg("path", { fill: "#0a109f", d: "M19 28 40 40V92L32 97 19 89Z" }),
      svg("path", { fill: "#0032ef", d: "M46 44 53 35 83 20V56L46 75V62L71 49V37L46 50Z" })),
    el("b", {}, "PlaceWright"), el("span", {}, "Server admin"));

/** Has the browser's tab show the game's icon, if it has one: PlaceWright's stays where not. */
function showInTab() {
  const link = document.querySelector('link[rel="icon"]');
  if (!front.icon) return;
  link.type = "image/png";
  link.href = front.icon;
}

/** The game's icon, or its initials where it has none. */
function icon() {
  if (front.icon) return el("img", { class: "icon", src: front.icon, alt: "" });
  const words = front.name.match(/[\p{L}\p{N}]+/gu) ?? ["?"];
  const initials = words.length > 1 ? [...words[0]][0] + [...words[1]][0] : [...words[0]].slice(0, 2).join("");
  return el("div", { class: "icon initials", "aria-hidden": "true" }, initials.toUpperCase());
}

// ---- The sign-in

function showSignIn(why) {
  clear();
  document.title = `Sign in · ${front.name}`;
  const name = el("input", { id: "user", autocomplete: "username", required: true, autocapitalize: "none", spellcheck: "false" });
  const password = el("input", { id: "pass", type: "password", autocomplete: "current-password", required: true });
  const fault = el("p", { class: "fault", role: "alert", hidden: !why }, why);
  const go = el("button", { type: "submit", class: "button primary" }, "Sign in");
  const submit = async (event) => {
    event.preventDefault();
    if (go.disabled) return;
    go.disabled = true;
    try {
      await send("sign-in", { name: name.value, password: password.value });
      await showPanel();
    } catch (error) {
      put(fault, error.message);
      fault.hidden = false;
      password.select();
    } finally {
      go.disabled = false;
    }
  };
  const show = el("input", { type: "checkbox", change: () => (password.type = show.checked ? "text" : "password") });
  put(root,
    el("main", { class: "sign-in" }, el("div", {}, brand(),
      el("div", { class: "sheet" },
        el("div", { class: "name" }, icon(),
          el("div", {}, el("div", { class: "soft" }, "Sign in to manage"), el("h1", {}, front.name), el("div", {}, front.address))),
        el("form", { method: "post", submit }, field("Username", name), field("Password", password),
          el("label", { class: "check" }, show, "Show the password"), fault, go),
        el("div", { class: "foot" }, el("span", {}, "Forgot the password, or setting up? On the server, run"),
          el("code", {}, "placewright-server admin set-password"))))));
  name.focus();
}

// ---- The panel

async function showPanel() {
  const { name } = await read("who");
  clear();
  const state = el("span", {}, chip("Running", "good"));
  const count = (words) => {
    const number = el("b", {}, "–");
    return { number, shown: el("div", { class: "count" }, number, el("span", { class: "soft" }, words)) };
  };
  const playing = count("playing now");
  const running = count("game servers");
  const version = el("span", { class: "note" });
  const up = el("span", { class: "note" });
  const who = el("span", { id: "who" }, name);
  const leave = el("button", { type: "button", id: "sign-out", click: signOut }, "Sign out");
  const tabs = el("div", {}, Object.entries(SCREENS).map(([id, screen]) => el("a", { href: `#${id}` }, screen.title)));
  const main = el("main");
  put(root,
    el("header", { class: "heading" },
      el("div", { class: "bar" }, el("div", { class: "within" }, brand(), el("div", { class: "who" }, who, leave))),
      el("div", { class: "within" },
        el("div", { class: "game" },
          el("div", { class: "name" }, icon(),
            el("div", {}, el("div", { class: "note" }, "You are managing the game"), el("div", { class: "title" }, front.name),
              el("div", { class: "state" }, state, el("span", {}, front.address)))),
          el("div", { class: "counts" }, el("div", {}, playing.shown, running.shown), el("div", {}, version, up))),
        el("nav", { "aria-label": front.name }, tabs))),
    main);

  ends.push(watch("game", (game) => {
    const restarts = game.restarts_in !== null;
    put(state, chip(restarts ? "Restarting soon" : game.state, !restarts && game.state === "Running" ? "good" : "warn"));
    put(playing.number, String(game.players));
    put(running.number, String(game.servers));
    put(running.shown.lastChild, game.servers === 1 ? "game server" : "game servers");
    put(version, game.version);
    put(up, `Up ${lasting(game.up_seconds)}`);
  }, (error) => {
    if (error.status !== 401) put(state, chip("Not answering", "bad"));
  }));

  // What ends with the screen that is shown.
  let screenEnds = [];
  const turn = () => {
    for (const end of screenEnds.splice(0)) end();
    const [id, ...rest] = location.hash.slice(1).split("/");
    const named = Object.hasOwn(SCREENS, id) ? id : "overview";
    const screen = SCREENS[named];
    document.title = `${screen.title} · ${front.name}`;
    for (const tab of tabs.children) {
      if (tab.hash === `#${named}`) {
        tab.setAttribute("aria-current", "page");
        const nav = tabs.parentElement;
        nav.scrollLeft = tab.offsetLeft - nav.offsetLeft - (nav.clientWidth - tab.offsetWidth) / 2;
      } else {
        tab.removeAttribute("aria-current");
      }
    }
    const head = el("div", { class: "actions" });
    const under = el("p", { hidden: !screen.under }, screen.under);
    put(main, el("div", { class: "screen-head" }, el("div", {}, el("h1", {}, screen.title), under), head));
    screen.show(main, {
      head,
      at: rest.join("/"),
      goes: (at) => history.replaceState(null, "", at ? `#${named}/${at}` : `#${named}`),
      under: (words) => {
        put(under, words);
        under.hidden = !words;
      },
      watch: (...given) => {
        const stop = watch(...given);
        screenEnds.push(stop);
        return stop;
      },
      renamed: (to) => put(who, to),
    });
  };
  addEventListener("hashchange", turn);
  ends.push(() => {
    removeEventListener("hashchange", turn);
    for (const end of screenEnds.splice(0)) end();
  });
  turn();
}

async function signOut() {
  try {
    await send("sign-out");
  } catch (error) {
    if (error.status === 0) return showSignIn("The server does not answer, so you may still be signed in.");
  }
  showSignIn();
}

onSignedOut((refused) => {
  // At the sign-in there is nothing to end.
  if (root.querySelector("header")) showSignIn(refused.message === "Sign in first." ? "You have been signed out." : refused.message);
});

async function start() {
  try {
    front = await read("front");
  } catch (error) {
    put(root, el("main", {}, el("p", { class: "fault" }, error.message)));
    return;
  }
  showInTab();
  try {
    await showPanel();
  } catch (error) {
    showSignIn(error.status === 401 && error.message === "Sign in first." ? null : error.message);
  }
}

start();
