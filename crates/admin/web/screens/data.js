// Player data. Its routes are in src/screens/data.rs.
import { ago, askPassword, asking, busy, button, chip, dialog, el, field, put, read, select, send, toast, typed, when } from "../lib.js";

const DEFAULT_SCOPE = "global";
const bytes = new Intl.NumberFormat("en-GB");

/** A time within a sentence: `today 14:05`. */
const whenIn = (ms) => when(ms).replace(/^[TY]/, (first) => first.toLowerCase());
const storeName = (at) => (at.store === "" ? "Global data store" : at.store) + (at.ordered ? " (ordered)" : "");
const isSame = (a, b) => JSON.stringify(a) === JSON.stringify(b);

/** What is shown of an entry's place beside its store: its key, and its scope if it has one of
 * its own. */
const keyName = (at) => (at.scope === DEFAULT_SCOPE || at.store === "" ? at.key : `${at.scope}/${at.key}`);

/** A line of a list, which opens something. */
function line(title, under, act, ...marks) {
  const made = el("button", { type: "button", class: "pick", "aria-pressed": "false" },
    el("span", { class: "pick-title" }, title, marks), under && el("code", {}, under));
  made.addEventListener("click", () => busy(made, act));
  return made;
}

/** A list read a page at a time: `next(last)` gives `{ items, more }` of what follows the last
 * item, or of the beginning. */
function pages(next, draw, none) {
  const lines = el("div", { class: "picks" });
  const more = button("Show more", async () => add(await next(last)), "");
  more.hidden = true;
  const empty = el("p", { class: "soft", hidden: true }, none);
  let last = null;
  const add = (given) => {
    lines.append(...given.items.map(draw));
    last = given.items.at(-1) ?? last;
    more.hidden = !given.more;
    empty.hidden = lines.childElementCount > 0;
  };
  const made = el("div", { class: "stack" }, lines, empty, more);
  made.first = async () => {
    const given = await next(null);
    lines.replaceChildren();
    last = null;
    add(given);
  };
  return made;
}

export default {
  title: "Player data",
  under: "What the game’s scripts have saved in its data stores",
  async show(root, page) {
    let first = page.at || null;
    const list = el("section", { class: "card side" });
    const main = el("section", { class: "card wide" });
    const older = el("section", { class: "card narrow" });
    const columns = el("div", { class: "row data" }, list, main, older);
    const top = el("div", { class: "finder" });
    // The entry that is open, and what ends with it.
    let open = null;
    let editing = false;
    // Each opening and each list has a number, so that a late answer is not shown over a newer.
    let turn = 0;
    let listing = 0;

    const failed = (into, error) => {
      if (error.status === 401) return;
      put(into, el("p", { class: "fault", role: "alert" }, error.message));
    };

    const close = (words) => {
      open = null;
      editing = false;
      turn += 1;
      main.hidden = older.hidden = !words;
      if (words) {
        older.hidden = true;
        put(main, el("p", { class: "soft" }, words));
      }
    };

    /** Whether an edit under way may be dropped. */
    const mayLeave = async () => {
      if (!editing) return true;
      return dialog({ title: "Leave without saving?", words: "What you changed is not saved.", action: "Leave", kind: "danger" }, () => {});
    };

    const mark = () => {
      for (const one of list.querySelectorAll(".pick")) {
        one.setAttribute("aria-pressed", String(Boolean(open && one.at && isSame(one.at, open.at))));
      }
    };

    /** Opens an entry by its place, or by its path in a list over every scope. */
    const openEntry = async (fields, from) => {
      if (!(await mayLeave())) return;
      editing = false;
      const mine = ++turn;
      let found;
      try {
        found = await read(asking("data/entry", fields));
      } catch (error) {
        if (mine === turn) {
          close(" ");
          failed(main, error);
        }
        return;
      }
      if (mine !== turn) return;
      if (from) from.at = found.at;
      open = found;
      mark();
      view();
      if (from && innerWidth < 900) main.scrollIntoView({ block: "start" });
    };
    const openAgain = () => openEntry(open.at);

    const playing = el("div", { class: "notice", hidden: true });
    const warn = (now) => {
      playing.hidden = !now.length;
      const names = now.map((one) => one.name ?? `Player ${one.user}`).join(" and ");
      put(playing, el("strong", {}, `${names} ${now.length > 1 ? "are" : "is"} playing. `),
        "The game may save over your change, at the latest when they leave.",
         " Kick them first to be sure it stays.");
    };
    page.watch(() => asking("data/playing", { users: open ? open.about.join(",") : "" }), (now) => {
      if (!open) return;
      open.playing = now.playing;
      warn(now.playing);
    });

    const saved = (latest) => latest
      ? `Saved ${whenIn(latest.saved)}, ${bytes.format(latest.bytes)} byte${latest.bytes === 1 ? "" : "s"}`
      : "Removed. Its older versions are kept for 30 days";

    const head = (...buttons) => {
      const { at, latest } = open;
      return el("div", { class: "entry-head" },
        el("div", {}, el("h2", {}, storeName(at)), el("code", { class: "soft" }, keyName(at)), el("div", { class: "note" }, saved(latest))),
        el("div", { class: "actions" }, buttons));
    };

    const view = () => {
      const { latest } = open;
      main.hidden = false;
      editing = false;
      warn([]);
      put(main, el("div", { class: "stack entry" },
        head(latest?.editable && button("Edit", edit), button("Erase", erase, "quiet-danger")),
        latest && el("pre", { class: "value", tabindex: "0", "aria-label": "Saved value" }, latest.value),
        latest && !latest.editable && el("p", { class: "note" }, "This is not JSON, so it cannot be edited here."),
        latest?.metadata && el("details", {}, el("summary", {}, "Metadata"), el("pre", { class: "value" }, latest.metadata))));
      versions();
    };

    const erase = async () => {
      const { at } = open;
      const done = await askPassword({
        title: `Erase ${keyName(at)}?`,
        words: "It is gone with all its older versions, and cannot be put back. This is for what the game saved of a player who was deleted.",
        action: "Erase",
        kind: "danger",
      }, (password) => send("data/erase", { password, at }));
      if (!done) return;
      list.querySelector('.pick[aria-pressed="true"]')?.remove();
      close("It is erased.");
      toast("Erased.");
    };

    const edit = () => {
      editing = true;
      const { at } = open;
      const box = el("textarea", { class: "value", id: "value", rows: at.ordered ? 2 : 16, spellcheck: "false", autocapitalize: "none", autocomplete: "off", "aria-label": "Saved value", value: open.latest.value });
      const newer = el("div", { class: "stack", hidden: true });
      const save = (kick) => async () => {
        const done = await askPassword({
          title: `Save ${storeName(at)}`,
          words: at.ordered
            ? "An ordered store keeps no older versions. The value it replaces is written down in Admin access."
            : "The value it replaces stays as an older version for 30 days.",
          action: kick ? "Kick and save" : "Save",
        }, async (password) => {
          try {
            await send("data/save", { password, at, version: open.latest.version, value: box.value, kick });
          } catch (error) {
            if (error.status !== 409) throw error;
            conflict(error);
            return;
          }
          editing = false;
        });
        if (!done || editing) return;
        toast("Saved.");
        await openAgain();
      };
      // The game saved meanwhile: what it saved is shown beside what was typed, which can
      // then be saved over that version.
      const conflict = (error) => {
        newer.hidden = false;
        const { now } = error.given;
        if (now) open = now;
        const latest = now?.latest;
        put(newer, el("div", { class: "notice" }, el("strong", {}, `${error.message} `),
          latest
            ? "This is what is there now. Take from it what you need, and save again to replace it."
            : "It has been removed. Cancel to see its older versions."),
          latest && el("pre", { class: "value", id: "newer" }, latest.value));
        if (now) put(made.querySelector(".note"), saved(latest));
        put(headed, latest ? buttons() : button("Cancel", openAgain));
        newer.scrollIntoView({ block: "nearest" });
      };
      const buttons = () => [
        button("Cancel", async () => {
          if (box.value !== open.latest.value && !(await mayLeave())) return;
          editing = false;
          await openAgain();
        }),
        open.playing.length === 1 && button("Kick and save", save(open.playing[0].user)),
        button("Save", save(null), "primary"),
      ];
      const made = head(buttons());
      const headed = made.lastChild;
      warn(open.playing);
      put(main, el("div", { class: "stack entry" }, made, playing, newer, box));
      older.hidden = true;
      box.focus();
    };

    const versions = () => {
      const { at, latest } = open;
      older.hidden = at.ordered;
      if (at.ordered) return;
      const putBack = (version) => async () => {
        const { value } = await read(asking("data/version", { ...at, version: version.version }));
        const done = await askPassword({
          title: `Put back the version of ${whenIn(version.saved)}?`,
          words: "What is there now stays as an older version for 30 days.",
          inside: [el("pre", { class: "value", tabindex: "0", "aria-label": "The older value" }, value)],
          action: "Put back",
        }, async (password) => {
          await send("data/put-back", { password, at, version: latest?.version ?? null, put: version.version });
        });
        if (done) toast("Put back.");
        await openAgain();
      };
      const lines = pages(async (last) => {
        const given = last ? await read(asking("data/versions", { ...at, before: last.version })) : open.versions;
        return { items: given.older, more: given.more };
      }, (version) => {
        const go = !version.removed && button("Put back", putBack(version));
        if (go) go.setAttribute("aria-label", `Put back the version of ${when(version.saved)}`);
        return el("div", { class: "version" },
          el("div", {}, el("div", { class: "strong" }, when(version.saved)),
            el("span", { class: "note" }, version.removed ? "Removed" : version.here ? "By the admin" : "By the game")), go);
      }, "There are none.");
      put(older, el("div", { class: "card-head" }, el("h2", {}, "Earlier versions")), lines);
      lines.first();
    };

    /** Puts a list in the left card. */
    const showList = async (title, back, lines) => {
      const mine = ++listing;
      put(list, el("div", { class: "card-head" }, el("h2", {}, title), back), lines);
      list.hidden = false;
      try {
        await lines.first();
      } catch (error) {
        if (mine === listing) failed(lines, error);
        return;
      }
      if (mine === listing) mark();
    };

    // ---- By player

    const byPlayer = () => {
      const box = el("input", { id: "player", type: "search", placeholder: "Name or id", autocapitalize: "none", autocomplete: "off", spellcheck: "false" });
      const state = el("div", { class: "beside" });
      let chosen = null;
      const choose = async (person) => {
        if (!(await mayLeave())) return;
        close();
        chosen = person;
        box.value = `${person.name} (${person.id})`;
        put(state);
        stop.now();
        const entries = pages(async (last) => {
          const given = await read(asking("data/of", { user: person.id, ...last?.at }));
          return { items: given.entries, more: given.more };
        }, (found) => {
          const made = line(storeName(found.at), keyName(found.at), () => openEntry(found.at, made), found.removed && chip("Removed"));
          made.at = found.at;
          return made;
        }, "No entry names this player, by id in its key or in the users it was saved with. If the game keys its data another way, browse the stores.");
        await showList("Entries", null, entries);
        if (chosen === person && !open) list.querySelector(".pick")?.click();
      };
      const find = async () => {
        if (!(await mayLeave())) return;
        close();
        chosen = null;
        put(state);
        const text = box.value.replace(/^.*\((\d+)\)\s*$/, "$1");
        const people = pages(async () => {
          const given = await read(asking("data/people", { text }));
          return { items: given.people, more: false, cut: given.more };
        }, (person) => line(person.name, `${person.id}`, () => choose(person),
          el("span", { class: "note" }, person.seen ? ago(person.seen) : "")), "No player has that name or id.");
        await showList(text ? "Players found" : "Players seen last", null, people);
      };
      typed(box, find);
      const stop = page.watch(() => asking("data/playing", { users: chosen ? chosen.id : "" }), (now) => {
        const [here] = now.playing;
        put(state, chosen && here && here.user === chosen.id && chip(`Playing on server ${here.server}`));
      });
      put(top, field("Player", box), state);
      close();
      // Who the address names, as a link from Players does, and only when it is opened.
      const given = first;
      first = null;
      if (given) {
        read(asking("data/people", { text: given })).then(({ people }) => {
          const person = people.find((one) => String(one.id) === given);
          // One who was deleted has no name any more, and may have entries.
          return person ? choose(person) : /^\d+$/.test(given) ? choose({ id: Number(given), name: "Deleted player" }) : find();
        }).catch((error) => failed(list, error));
      } else {
        find();
      }
    };

    // ---- By store

    const byStore = () => {
      close();
      const stores = () => {
        const prefix = el("input", { id: "store", type: "search", autocapitalize: "none", autocomplete: "off", spellcheck: "false" });
        const show = async () => {
          if (!(await mayLeave())) return;
          close();
          let ordered = false;
          const lines = pages(async (last) => {
            const ask = (after) => read(asking("data/stores", { prefix: prefix.value, ordered, after }));
            let given = await ask(last && last.ordered === ordered ? last.name : null);
            const items = given.stores.map((store) => ({ ...store, ordered }));
            if (!given.more && !ordered) {
              ordered = true;
              given = await ask(null);
              items.push(...given.stores.map((store) => ({ ...store, ordered })));
            }
            return { items, more: given.more };
          }, (store) => line(storeName({ store: store.name, ordered: store.ordered }), null, () => keys(store),
            el("span", { class: "note" }, ago(store.saved))), "There is no such store.");
          const first = lines.first;
          lines.first = () => {
            ordered = false;
            return first();
          };
          await showList("Stores", null, lines);
        };
        typed(prefix, show);
        put(top, field("Store begins with", prefix));
        show();
      };
      const keys = async (store) => {
        if (!(await mayLeave())) return;
        close();
        const at = { ordered: store.ordered, store: store.name };
        const prefix = el("input", { id: "key", type: "search", autocapitalize: "none", autocomplete: "off", spellcheck: "false" });
        const scope = el("input", { id: "scope", placeholder: at.ordered ? DEFAULT_SCOPE : "Every scope", autocapitalize: "none", autocomplete: "off", spellcheck: "false" });
        const removed = el("input", { type: "checkbox", id: "removed" });
        const order = select([["", "Greatest first"], ["true", "Least first"]], "");
        const ranked = () => {
          const where = scope.value || DEFAULT_SCOPE;
          return pages(async (last) => {
            const given = await read(asking("data/ranks", { store: at.store, scope: where, prefix: prefix.value, least: order.value, rank: last?.value, after: last?.key }));
            return { items: given.ranks, more: given.more };
          }, (found) => {
            const own = { ...at, scope: where, key: found.key };
            const made = line(bytes.format(found.value), found.key, () => openEntry(own, made));
            made.at = own;
            return made;
          }, "There is no such key.");
        };
        const plain = () => {
          // Within one scope a key is given alone, and over all of them as its path. What is
          // typed is the start of a key, which over all of them has no place in the path.
          const all = !scope.value;
          const where = all ? null : scope.value;
          const start = all && prefix.value && !prefix.value.includes("/") ? `${at.store === "" ? "u" : DEFAULT_SCOPE}/${prefix.value}` : prefix.value;
          return pages(async (last) => {
            const given = await read(asking("data/keys", { ...at, scope: where, prefix: start, removed: removed.checked, after: last }));
            return { items: given.keys, more: given.more };
          }, (key) => {
            const shown = all && key.startsWith(`${DEFAULT_SCOPE}/`) ? key.slice(DEFAULT_SCOPE.length + 1) : key;
            const made = line(shown, null, () => openEntry(all ? { ...at, path: key } : { ...at, scope: where, key }, made));
            return made;
          }, "There is no such key.");
        };
        const show = async () => {
          if (!(await mayLeave())) return;
          close();
          await showList(storeName(at), el("button", { type: "button", class: "link-button", click: async () => (await mayLeave()) && stores() }, "All stores"), at.ordered ? ranked() : plain());
        };
        typed(prefix, show);
        typed(scope, show);
        removed.addEventListener("change", show);
        order.addEventListener("change", show);
        put(top, field("Key begins with", prefix), field("Scope", scope),
          at.ordered ? field("Order", order) : el("label", { class: "check" }, removed, "Those removed too"));
        await show();
      };
      stores();
    };

    const loading = el("p", { class: "soft" }, "Reading…");
    root.append(loading);
    let about;
    try {
      about = await read("data");
    } catch (error) {
      failed(loading, error);
      return;
    }
    loading.remove();
    if (!about.shared) {
      root.append(eachItsOwn());
      return;
    }
    let way = byPlayer;
    const turnTo = button("Browse the stores", async () => {
      if (!(await mayLeave())) return;
      editing = false;
      way = way === byPlayer ? byStore : byPlayer;
      put(turnTo, way === byPlayer ? "Browse the stores" : "Find a player");
      way();
    });
    page.head.append(turnTo);
    root.append(top, columns);
    list.hidden = true;
    way();
  },
};

/** What is said where the coordinator has no data store that all the game's servers share. */
export const eachItsOwn = () =>
  el("section", { class: "card stack" },
    el("h2", {}, "Each machine keeps data of its own"),
    el("p", {}, "The machines that host this game each save players’ data in their own folder, so there is none to show here. A player who is sent to another machine finds nothing of theirs there."),
    el("p", {}, "To have one data store for all of them, give the coordinator and every agent the same ", el("code", {}, "data-url"), " in server.toml: a Postgres database."));
