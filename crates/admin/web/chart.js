// A chart of a few lines over time, or of one line with its area, and the same figures as a
// table. It has one axis, and a gap where nothing was measured.
//
//   const made = chart({ words: (v) => `${v} players` });
//   root.append(made);
//   made.draw({ from, step, lines: [{ name: "Players", values }] });
//
// `from` is when the first value's step begins and `step` how long each is, in milliseconds;
// a value that is null is a gap. A line's `slot`, from 0 to 3, is its colour, or else its
// place among the lines: what keeps its slot keeps its colour.
import { el, put, svg, when } from "./lib.js";

const DAY_MS = 24 * 60 * 60 * 1000;
const clock = new Intl.DateTimeFormat("en-GB", { hour: "2-digit", minute: "2-digit" });
const weekday = new Intl.DateTimeFormat("en-GB", { weekday: "short", day: "numeric" });

/** The marks of an axis that holds `most`: round numbers from 0, five steps of them at most.
 * With `whole` each is a whole number, as what is counted has no half. */
export function marks(most, whole = false) {
  if (!(most > 0)) return [0, 1];
  const size = 10 ** Math.floor(Math.log10(most / 4));
  const steps = [1, 2, 2.5, 5, 10].map((n) => n * size).filter((n) => !whole || Number.isInteger(n));
  const step = steps.find((n) => n * 5 >= most * 0.999);
  const count = Math.max(Math.ceil((most / step) * 0.999), 1);
  return Array.from({ length: count + 1 }, (_, i) => Number((i * step).toPrecision(6)));
}

/** Makes a chart. `words` are a value's in the tooltip and the table, and `axis` at the axis;
 * `whole` has the axis mark whole numbers alone; `fixed` are its marks, where they do not
 * follow the values; `limit` is a line across, `{ at, words }`; `height` is the plot's. */
export function chart({ words = String, axis = String, whole = false, fixed = null, limit = null, height = 170 } = {}) {
  const legend = el("div", { class: "legend" });
  const levels = el("div", { class: "levels", "aria-hidden": "true" });
  const drawing = svg("svg", { viewBox: "0 0 1000 1000", preserveAspectRatio: "none", "aria-hidden": "true" });
  const cross = el("div", { class: "cross", hidden: true });
  const tip = el("div", { class: "tip", hidden: true });
  const limited = el("div", { class: "limit", hidden: true }, limit && el("span", {}, limit.words));
  const plot = el("div", { class: "plot", tabindex: "0", role: "group" }, levels, drawing, limited, cross, tip);
  plot.style.height = `${height}px`;
  const times = el("div", { class: "times", "aria-hidden": "true" });
  const none = el("p", { class: "nothing soft" }, "Nothing was measured in this time.");
  const said = el("div", { class: "unseen", role: "status" });
  const drawn = el("div", { class: "drawn" }, plot, times, none);
  const list = el("div", { class: "scroll as-table", tabindex: "0", hidden: true });
  const turn = el("button", { type: "button", class: "link-button as-what", "aria-pressed": "false" }, "Show as a table");
  const made = el("div", { class: "chart" }, legend, drawn, list, turn, said);

  let data = { from: 0, step: 1, lines: [] };
  let top = 1;
  let count = 0;
  // The step that is looked at.
  let at = null;

  const across = (i) => (count > 1 ? i / (count - 1) : 1);
  const slot = (line, i) => line.slot ?? i;
  const given = (v) => v !== null && v !== undefined;
  const time = (i) => data.from + i * data.step;

  const look = (i, aloud = false) => {
    at = i;
    cross.hidden = tip.hidden = i === null;
    if (i === null) return;
    const there = data.lines.map((line, n) => ({ line, n, value: line.values[i] }));
    cross.style.left = `${across(i) * 100}%`;
    put(cross, there.filter(({ value }) => given(value)).map(({ line, n, value }) => {
      const dot = el("i", { class: `dot c${slot(line, n)}` });
      dot.style.top = `${(1 - Math.min(value / top, 1)) * 100}%`;
      return dot;
    }));
    put(tip, el("div", { class: "note" }, when(time(i))), there.map(({ line, n, value }) =>
      el("div", {}, data.lines.length > 1 && el("i", { class: `key c${slot(line, n)}` }),
        el("strong", {}, given(value) ? words(value) : "–"), data.lines.length > 1 && el("span", {}, line.name))));
    // Beside the line, on the side with more room.
    const right = across(i) > 0.5;
    tip.style.left = right ? "auto" : `calc(${across(i) * 100}% + 12px)`;
    tip.style.right = right ? `calc(${(1 - across(i)) * 100}% + 12px)` : "auto";
    if (aloud) put(said, [...tip.children].map((part) => part.textContent).join(", "));
  };

  // The nearest step to the pointer that has a value, or else the nearest.
  const near = (event) => {
    const box = plot.getBoundingClientRect();
    const i = Math.round(((event.clientX - box.left) / box.width) * (count - 1));
    return Math.min(Math.max(i, 0), count - 1);
  };
  plot.addEventListener("pointermove", (event) => count && look(near(event)));
  plot.addEventListener("pointerdown", (event) => count && look(near(event)));
  plot.addEventListener("pointerleave", (event) => event.pointerType === "mouse" && look(null));
  plot.addEventListener("blur", () => look(null));
  plot.addEventListener("keydown", (event) => {
    const to = { ArrowLeft: (at ?? count) - 1, ArrowRight: (at ?? count - 2) + 1, Home: 0, End: count - 1, Escape: null }[event.key];
    if (to === undefined || !count) return;
    event.preventDefault();
    look(to === null ? null : Math.min(Math.max(to, 0), count - 1), true);
  });

  const path = (values) => {
    let d = "";
    values.forEach((value, i) => {
      if (!given(value)) return;
      const point = `${(across(i) * 1000).toFixed(1)} ${((1 - Math.min(value / top, 1)) * 1000).toFixed(1)}`;
      const begins = !given(values[i - 1]);
      d += `${begins ? "M" : "L"}${point}`;
    });
    return d;
  };
  // A value with a gap on each side is a dot: a line of no length, whose ends are round.
  const alone = (values) =>
    values.map((value, i) => {
      if (!given(value) || given(values[i - 1]) || given(values[i + 1])) return "";
      const point = `${(across(i) * 1000).toFixed(1)} ${((1 - Math.min(value / top, 1)) * 1000).toFixed(1)}`;
      return `M${point}L${point}`;
    }).join("");
  const area = (values) => {
    let d = "";
    values.forEach((value, i) => {
      if (!given(value)) return;
      const x = (across(i) * 1000).toFixed(1);
      if (!given(values[i - 1])) d += `M${x} 1000`;
      d += `L${x} ${((1 - Math.min(value / top, 1)) * 1000).toFixed(1)}`;
      if (!given(values[i + 1])) d += `L${x} 1000Z`;
    });
    return d;
  };

  const tabled = () => {
    const rows = [];
    for (let i = count - 1; i >= 0; i--) {
      if (data.lines.some((line) => given(line.values[i]))) {
        rows.push(el("tr", {}, el("th", { scope: "row" }, when(time(i))),
          data.lines.map((line) => el("td", { class: "right" }, given(line.values[i]) ? words(line.values[i]) : "–"))));
      }
    }
    const head = el("tr", {}, el("th", { scope: "col" }, "Time"), data.lines.map((line) => el("th", { scope: "col", class: "right" }, line.name)));
    put(list, el("table", {}, el("thead", {}, head), el("tbody", {}, rows)));
  };

  turn.addEventListener("click", () => {
    const table = list.hidden;
    list.hidden = !table;
    drawn.hidden = table;
    turn.setAttribute("aria-pressed", String(table));
    put(turn, table ? "Show as a chart" : "Show as a table");
    if (table) tabled();
  });

  made.draw = (now) => {
    data = now;
    count = Math.max(0, ...now.lines.map((line) => line.values.length));
    const all = now.lines.flatMap((line) => line.values).filter(given);
    const most = Math.max(...all, limit?.at ?? 0);
    const ticks = fixed ?? marks(most, whole);
    top = ticks[ticks.length - 1];
    put(levels, ticks.map((tick) => {
      const level = el("div", {}, el("span", {}, axis(tick)));
      level.style.top = `${(1 - tick / top) * 100}%`;
      return level;
    }));
    limited.hidden = !limit || !all.length;
    if (limit) limited.style.top = `${(1 - limit.at / top) * 100}%`;
    put(drawing,
      now.lines.length === 1 && svg("path", { class: `area c${slot(now.lines[0], 0)}`, d: area(now.lines[0].values) }),
      now.lines.map((line, n) => [["line", path], ["alone", alone]].map(([kind, drawn]) =>
        svg("path", { class: `${kind} c${slot(line, n)}`, "vector-effect": "non-scaling-stroke", d: drawn(line.values) }))));
    const long = count * now.step > 2 * DAY_MS;
    put(times, [0, 0.25, 0.5, 0.75, 1].map((part) => {
      const label = part === 1 ? "Now" : (long ? weekday : clock).format(time(Math.round(part * (count - 1))));
      return el("span", {}, label);
    }));
    put(legend, now.lines.length > 1 && now.lines.map((line, n) => el("span", {}, el("i", { class: `key c${slot(line, n)}` }), line.name)));
    legend.hidden = now.lines.length < 2;
    none.hidden = all.length > 0;
    plot.hidden = times.hidden = turn.hidden = !all.length;
    plot.setAttribute("aria-label", `A chart of ${now.lines.map((line) => line.name).join(", ")}. The arrow keys read its values.`);
    if (at !== null) look(at < count ? at : null);
    if (!list.hidden) tabled();
  };
  return made;
}
