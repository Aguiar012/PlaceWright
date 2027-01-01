// Purchases. Its routes are in src/screens/purchases.rs.
import { asking, button, chip, el, put, read, segments, table, typed, when } from "../lib.js";
import { eachItsOwn } from "./data.js";

const STATES = {
  given: ["Paid and given", "good"],
  paid: ["Paid, not yet given", "warn"],
  waiting: ["Waiting for payment", ""],
  declined: ["Declined", ""],
};
const DAY_MS = 24 * 60 * 60 * 1000;
const number = new Intl.NumberFormat("en-GB");
const day = new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "short", year: "numeric" });

const who = (line) => line.name ?? `Player ${line.user}`;
const price = (line) => line.amount ?? "The store’s price";
const count = (n, word) => `${number.format(n)} ${word}${n === 1 ? "" : "s"}`;

/** A number of the summary, with words above and under it. */
function tile(words) {
  const shown = el("div", { class: "tile-number" }, "–");
  const under = el("div", { class: "note" });
  const name = el("div", { class: "soft" }, words);
  return { name, shown, under, made: el("div", { class: "tile" }, name, shown, under) };
}

export default {
  title: "Purchases",
  under: "What players bought. Refunds are made with the payment provider.",
  async show(root, page) {
    let state = "all";
    // Those shown from the history, and where it goes on.
    let sales = [];
    let next = null;
    let orders = { orders: [], more: false };
    let turn = 0;

    const sold = tile("Last 7 days");
    const average = tile("Average order");
    const owed = tile("Paid, not yet given");
    const waiting = tile("Waiting for payment");
    const summary = el("section", { class: "card tiles" }, [sold, average, owed, waiting].map((one) => one.made));

    const find = el("input", { id: "find", type: "search", "aria-label": "Find an order", placeholder: "Player, item or reference", autocapitalize: "none", autocomplete: "off", spellcheck: "false", value: page.at || null });
    const date = el("input", { id: "day", type: "date", "aria-label": "Of one day" });
    const lines = table([
      { name: "When", width: 17 }, { name: "Player", width: 16 }, { name: "Item", width: 17 },
      { name: "Amount", width: 11, right: true }, { name: "State", width: 20 }, { name: "Reference", width: 19 },
    ], { least: 860, most: Infinity, none: "There are none." });
    const more = button("Show more", () => load(true));
    const note = el("p", { class: "note" });
    const notices = el("div", { class: "stack" });
    const fault = el("p", { class: "fault", role: "alert", hidden: true });

    /** When the day looked at begins and ends, by this browser's clock. */
    const span = () => {
      if (!date.value) return {};
      const from = new Date(`${date.value}T00:00`);
      const until = new Date(from);
      until.setDate(until.getDate() + 1);
      return { from: from.getTime(), until: until.getTime() };
    };

    const draw = () => {
      const { from, until } = span();
      const inDay = (order) => from === undefined || (order.at >= from && order.at < until);
      const kept = state === "declined" ? [] : orders.orders.filter((order) => inDay(order) && (state === "all" || order.state === state));
      const history = state === "paid" || state === "waiting" ? [] : sales;
      const all = [...kept, ...history].sort((a, b) => b.at - a.at);
      lines.fill(all.map((line) => {
        const [words, kind] = STATES[line.state];
        const reference = line.receipt ?? line.payment;
        return [when(line.at), el("span", { title: `User ${line.user}` }, who(line)), line.item,
          el("span", { title: `${number.format(line.robux)} Robux` }, price(line)),
          [chip(words, kind), line.why && el("div", { class: "note" }, line.why)],
          [el("div", { class: "note" }, line.through), reference && el("code", {}, reference)]];
      }));
      const isHistory = state === "all" || state === "declined";
      more.hidden = !isHistory || !next;
      put(more, all.length && !find.value && state === "all" ? "Show more" : "Look further back");
      put(note, orders.more && state !== "declined" && "Only the first 500 orders that are still kept are shown.");
      note.hidden = !note.textContent;
    };

    /** The orders that are still kept, of everyone. */
    const summarize = (all) => {
      const named = (each) => (each.length === 1 ? `${who(each[0])}, ${each[0].item}` : each.length ? `The newest is ${who(each[0])}’s, ${each[0].item}` : "");
      for (const [one, which] of [[owed, "paid"], [waiting, "waiting"]]) {
        const each = all.orders.filter((order) => order.state === which);
        put(one.shown, number.format(each.length) + (all.more ? "+" : ""));
        put(one.under, named(each));
      }
      const unpaid = all.orders.filter((order) => order.state === "paid").slice(0, 5);
      put(notices, unpaid.map((order) =>
        el("div", { class: "notice lined" },
          el("strong", {}, order.amount ? `${who(order)} paid ${order.amount} and has not been given ${order.item}. ` : `${who(order)} paid for ${order.item} and has not been given it. `),
          "The game is asked again when they next join, or buy something.")));
    };

    const load = async (further) => {
      const mine = further ? turn : ++turn;
      const fields = { text: find.value, ...span(), declined: state === "declined" ? true : null };
      try {
        const [history, kept] = await Promise.all([
          read(asking("purchases", { ...fields, after: further ? next : null })),
          further ? orders : read(asking("purchases/orders", { text: find.value })),
        ]);
        if (mine !== turn) return;
        sales = further ? [...sales, ...history.sales] : history.sales;
        next = history.next;
        orders = kept;
        fault.hidden = true;
        draw();
      } catch (error) {
        if (mine !== turn || error.status === 401) return;
        put(fault, error.message);
        fault.hidden = false;
      }
    };

    const sums = async () => {
      const { from, until } = span();
      const own = date.value;
      const given = await read(asking("purchases/totals", { from: from ?? Date.now() - 7 * DAY_MS, until }));
      if (own !== date.value) return;
      put(sold.name, own ? day.format(from) : "Last 7 days");
      put(sold.shown, (given.at_least ? "Over " : "") + (given.money.join(" + ") || "0"));
      put(sold.under, `${count(given.given, "order")} paid and given`, given.declined > 0 && `, ${number.format(given.declined)} declined`,
        given.unpriced > 0 && `. ${number.format(given.unpriced)} at a store’s own price, not added`);
      put(average.shown, given.average ?? "–");
      put(average.under, given.average ? `over ${count(given.given - given.unpriced, "order")}` : given.money.length > 1 ? "There are several currencies" : "");
    };
    const refuse = (error) => {
      if (error.status === 401) return;
      put(fault, error.message);
      fault.hidden = false;
    };

    const loading = el("p", { class: "soft" }, "Reading…");
    root.append(loading);
    let first;
    try {
      first = await read("purchases");
    } catch (error) {
      put(loading, error.message);
      return;
    }
    loading.remove();
    if (!first.shared) {
      root.append(eachItsOwn());
      return;
    }
    const again = () => {
      load(false);
    };
    typed(find, again);
    date.addEventListener("change", () => {
      again();
      sums().catch(refuse);
    });
    const filter = segments("Which orders", [["all", "All"], ["paid", "Not yet given"], ["waiting", "Waiting"], ["declined", "Declined"]], state, (now) => {
      const reads = now === "declined" || state === "declined";
      state = now;
      if (reads) again();
      else draw();
    });
    root.append(summary, el("div", { class: "finder level" }, filter, find, date), fault,
      el("section", { class: "card stack" }, lines, note, more), notices);
    again();
    sums().catch(refuse);
    // What is new is seen by itself in the summary; the list stays as it is being read.
    page.watch("purchases/orders", summarize, refuse, 10_000);
  },
};
