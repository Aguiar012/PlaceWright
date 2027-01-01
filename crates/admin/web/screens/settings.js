// Settings. Its routes are in src/screens/settings.rs, which says what each field is and
// what may be changed: nothing here decides that.
import { askPassword, button, card, chip, el, put, send, table, toast } from "../lib.js";
import { restartButton } from "../restart.js";

const EFFECTS = {
  "at-once": ["Applies at once", "good"],
  "new-servers": ["New servers only", ""],
  restart: ["Needs a restart", "warn"],
};
const WAYS = [["guest", "Guest key"], ["steam", "Steam"], ["google", "Google"], ["email", "Email"]];

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const plural = (n, words) => `${n} ${n === 1 ? words[0] : words[1]}`;
/** A value as the file writes it. */
const written = (value) => (value === null ? "unset" : JSON.stringify(value));
/** What a field holds now, whether or not it has a line of its own. */
const holds = (f) => {
  if (f.kind === "switch") return f.value ?? f.default ?? false;
  if (f.kind === "ways") return f.value ?? f.default ?? [];
  return f.value ?? null;
};
const listed = (value) => (Array.isArray(value) ? value.join(", ") : value ?? "");

/** The box of a field. `changed` is told of each change, with the value it has then. */
function box(f, now, held, changed) {
  const id = `set-${f.name}`;
  if (f.kind === "switch") {
    const made = el("input", { type: "checkbox", id, disabled: held, change: () => changed(made.checked) });
    made.checked = now === true;
    return made;
  }
  if (f.kind === "ways") {
    const boxes = WAYS.map(([way, words], i) => {
      const made = el("input", { type: "checkbox", id: i ? null : id, disabled: held, change: () => changed(WAYS.map(([w]) => w).filter((_, i) => boxes[i][0].checked)) });
      made.checked = now.includes(way);
      return [made, words];
    });
    return el("div", { class: "ways", role: "group", "aria-label": f.title }, boxes.map(([made, words]) => el("label", { class: "check" }, made, words)));
  }
  const props = { id, readonly: held, autocapitalize: "none", spellcheck: "false", autocomplete: "off" };
  if (f.kind === "secret") {
    const made = el("input", { ...props, type: "password", autocomplete: "new-password", value: now ?? "", placeholder: f.set ? "Set. Type to replace it" : "Not set", input: () => changed(made.value || null) });
    return made;
  }
  const number = f.kind === "number";
  const read = (text) => {
    if (!text) return null;
    if (number) return Number(text);
    if (f.kind !== "list") return text;
    const all = text.split(/[\s,]+/).filter(Boolean);
    return all.length > 1 ? all : all[0] ?? null;
  };
  const made = el("input", { ...props, type: number ? "number" : "text", min: number && 1, value: listed(now), placeholder: listed(f.default) || null, input: () => changed(read(made.value.trim())) });
  return made;
}

export default {
  title: "Settings",
  under: ["The coordinator’s ", el("code", {}, "server.toml"), ". Edits made to the file by hand show here too."],
  show(root, page) {
    const bar = el("section", { class: "unsaved", "aria-live": "polite", hidden: true });
    const notes = el("div", { class: "stack", hidden: true });
    const form = el("div", { class: "cards" });
    // What was typed and is not saved, by the field's name.
    const edits = new Map();
    let now = null;
    page.head.append(restartButton(page));
    root.append(bar, notes, form);

    const all = () => now.groups.flatMap((group) => group.fields);
    const save = async () => {
      const changes = Object.fromEntries(edits);
      const guarded = all().some((f) => f.guarded && edits.has(f.name));
      const sent = (password = "") => send("settings", { revision: now.revision, changes, password });
      if (guarded) {
        const did = await askPassword({
          title: "Change where this panel is",
          words: "From the next restart this panel is at its new address alone. If you cannot open it there, it can only be put right in server.toml on the server.",
          action: "Save",
        }, sent);
        if (!did) return;
      } else {
        try {
          await sent();
        } catch (error) {
          if (error.status === 409) stop.now();
          throw error;
        }
      }
      for (const [name, value] of Object.entries(changes)) if (same(edits.get(name), value)) edits.delete(name);
      // What was typed is in the file now, and is drawn from it.
      now = null;
      toast("Saved.");
      stop.now();
    };
    const undo = () => {
      edits.clear();
      draw();
    };
    const undoes = button("Undo all", undo);
    const saves = button("Save", save, "primary");

    const tell = () => {
      const lines = all().filter((f) => edits.has(f.name)).map((f) =>
        f.kind === "secret" ? `${f.name} = a new one` : `${f.name} = ${written(edits.get(f.name))}  (was ${written(holds(f))})`);
      const waits = now.waiting.map((w) => (w.values ? `${w.name} = ${written(w.values[1])}  (was ${written(w.values[0])})` : w.name));
      const [title, said] = lines.length
        ? [`${plural(lines.length, ["change", "changes"])} not saved`, lines]
        : [`${plural(waits.length, ["change waits", "changes wait"])} for a restart`, waits];
      bar.hidden = !said.length;
      put(bar, el("div", {}, el("strong", {}, title), said.map((line) => el("div", { class: "mono" }, line))),
        lines.length > 0 && el("div", { class: "actions" }, undoes, saves));
    };

    const line = (f, held) => {
      const changed = (value) => {
        if (f.kind !== "secret" && same(value, holds(f))) edits.delete(f.name);
        else if (f.kind === "secret" && !value) edits.delete(f.name);
        else edits.set(f.name, value);
        tell();
      };
      const value = edits.has(f.name) ? edits.get(f.name) : f.kind === "secret" ? null : holds(f);
      return el("div", { class: "setting-line" },
        el("div", {}, el("label", { for: `set-${f.name}` }, f.title), " ", el("code", { class: "soft" }, f.name), el("div", { class: "note" }, f.note)),
        el("div", {}, box(f, value, held || f.flag, changed)),
        el("div", {}, f.flag ? chip("Given as a flag") : chip(...EFFECTS[f.effect])),
        f.flag && el("div", { class: "note whole" }, `--${f.name === "admin-panel" ? "no-admin-panel" : f.name} was given when the server was started, and wins over the file. Change it there.`));
    };
    const draw = () => {
      const held = Boolean(now.locked);
      put(notes,
        now.undone && el("div", { class: "toast bad", role: "alert" }, `The server could not start with the last settings, and went back to those before: ${now.undone}`),
        now.locked && el("div", { class: "toast warn", role: "status" }, now.locked),
        now.wrong && el("div", { class: "toast bad", role: "alert" }, `The file will not do as it is now: ${now.wrong}`));
      notes.hidden = !notes.firstChild;
      const machine = table(
        [{ name: "Setting", width: 26 }, { name: "Value", width: 40 }, { name: "Why it is not editable", width: 34 }],
        { least: 560, most: 30 });
      machine.fill(now.machine.map((m) => [m.name, m.value, m.why]));
      put(form,
        now.groups.map((group) => card(group.title, null, group.fields.map((f) => line(f, held)))),
        card("Set on the server only", el("span", { class: "note" }, "Shown here, changed in the file"), machine));
      tell();
    };
    const stop = page.watch("settings", (read) => {
      const before = now;
      now = read;
      // Drawn again only when something is different, so that typing is not disturbed.
      if (!before || !same({ ...before, waiting: 0 }, { ...read, waiting: 0 })) draw();
      else tell();
    }, (error) => {
      if (!now && error.status !== 401) {
        put(notes, el("div", { class: "toast bad" }, error.message));
        notes.hidden = false;
      }
    });
  },
};
