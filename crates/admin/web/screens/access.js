// Admin access. Its routes are in src/screens/access.rs.
import { ago, askPassword, busy, button, card, chip, el, field, row, select, send, table, toast, when } from "../lib.js";

const OUTCOMES = {
  "signed-in": ["Signed in", "good"],
  wrong: ["Wrong password", "warn"],
  "not-allowed": ["Refused, not allowed", "bad"],
  "must-wait": ["Refused, must wait", "bad"],
  "full-hour": ["Refused, too many", "bad"],
};

const minutes = (n) => (n % 60 || n < 60 ? `${n} minutes` : n === 60 ? "1 hour" : `${n / 60} hours`);
const times = (...all) => all.map((n) => [n, minutes(n)]);

/** The limits, as boxes: drawn once, so that what is typed stays while the rest is read
 * again. */
function protection(now, again) {
  const beside = (words, box) => {
    const made = field(words, box);
    made.className = "setting beside";
    return made;
  };
  const above = (...given) => {
    const made = field(...given);
    made.classList.add("setting");
    return made;
  };
  const { limits } = now;
  const tries = select([3, 5, 10].map((n) => [n, `${n}`]), limits.tries);
  const wait = select(times(5, 15, 60), limits.wait, minutes);
  const idle = select(times(15, 30, 120), limits.idle, minutes);
  const life = select(times(60, 720, 1440), limits.life, minutes);
  const allowed = el("input", { id: "allowed", value: limits.allowed, autocapitalize: "none", spellcheck: "false" });
  const save = () =>
    askPassword({
      title: "Change who can open this panel",
      words: "Your password is asked for again before any change here.",
      action: "Save",
    }, async (password) => {
      const given = { tries, wait, idle, life };
      const numbers = Object.fromEntries(Object.entries(given).map(([name, box]) => [name, Number(box.value)]));
      const saved = await send("access/limits", { password, ...numbers, allowed: allowed.value });
      allowed.value = saved.limits.allowed;
    }).then((did) => {
      if (!did) return;
      toast("Saved.");
      again();
    });
  return card("Protection", null,
    above("This panel listens on", el("input", { value: now.listen, readonly: true }),
      "This is admin-listen in server.toml, and a change needs a restart. 127.0.0.1 lets in this server’s own machine, a proxy on it, and an SSH tunnel to it."),
    beside("Wrong passwords before an address must wait", tries),
    beside("How long it waits, doubling each time", wait),
    beside("Sign out after no activity for", idle),
    beside("Sign out in any case after", life),
    above("Only from these addresses", allowed, `Leave it empty to allow any. Yours is ${now.address}.`),
    button("Save", save, "primary"));
}

function login(now, page, again) {
  const name = el("input", { id: "new-name", value: now.name, autocomplete: "username", required: true, autocapitalize: "none", spellcheck: "false" });
  const password = el("input", { id: "password-now", type: "password", autocomplete: "current-password", required: true });
  const fresh = el("input", { id: "new-password", type: "password", autocomplete: "new-password" });
  const go = el("button", { type: "submit", class: "button primary" }, "Change");
  const submit = (event) => {
    event.preventDefault();
    busy(go, async () => {
      await send("access/login", { name: name.value, password: password.value, new_password: fresh.value });
      page.renamed(name.value.trim());
      password.value = fresh.value = "";
      toast("Changed. Every other session is signed out.");
      again();
    });
  };
  return card("Username and password", null,
    el("form", { method: "post", class: "stack", submit },
      field("Username", name),
      field("Password now", password),
      field("New password", fresh,
        "At least 14 characters. Common passwords are refused. Leave it empty to change the username alone. Every other session is signed out."),
      el("div", {}, go)));
}

export default {
  title: "Admin access",
  under: "Who can open this panel, and what they did",
  show(root, page) {
    const sessions = table(
      [{ name: "Browser", width: 38 }, { name: "Address", width: 32 }, { name: "Last active", width: 30 }],
      { least: 420 });
    const attempts = table(
      [{ name: "When", width: 26 }, { name: "Address", width: 32 }, { name: "Result", width: 42 }],
      { least: 440 });
    const actions = table(
      [{ name: "When", width: 18 }, { name: "Action", width: 57 }, { name: "Address", width: 25 }],
      { least: 600 });
    const others = el("button", { type: "button", class: "link-button danger", click: () =>
      askPassword({
        title: "Sign out the others",
        words: "Every session but this one ends at once.",
        action: "Sign out the others",
        kind: "danger",
      }, (password) => send("access/sign-out-others", { password })).then((did) => {
        if (!did) return;
        toast("Every other session is signed out.");
        stop.now();
      }) }, "Sign out the others");

    let boxes = null;
    const stop = page.watch("access", (now) => {
      if (!boxes) {
        const again = () => stop.now();
        boxes = row(protection(now, again), login(now, page, again));
        boxes.firstChild.style.flexGrow = 1.2;
        root.append(boxes,
          row(card("Signed in now", others, sessions), card("Sign-in attempts", null, attempts)),
          card("What was done", el("span", { class: "note" }, "Kept for 90 days. It cannot be edited from this panel"), actions));
      }
      others.hidden = now.sessions.length < 2;
      sessions.fill(now.sessions.map((s) => [s.browser, s.address, s.own ? "This one" : ago(s.seen)]));
      attempts.fill(now.attempts.map((a) => {
        const [words, kind] = OUTCOMES[a.outcome] ?? [a.outcome, ""];
        return [when(a.at), a.address, chip(a.times > 1 ? `${words}, ${a.times} times` : words, kind)];
      }));
      actions.fill(now.actions.map((a) => [when(a.at), a.action, a.address]));
    });
  },
};
