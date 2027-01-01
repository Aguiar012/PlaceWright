// The admin panel's log and its charts, driven over Chrome's DevTools protocol at a
// computer's and a phone's width: a line that is markup, each filter, the pause, and the
// charts under the pointer, with the keys and as a table.
//
// Usage: node admin-log.mjs <panel url> <chrome> <work folder> <name> <password> <markup>
//
// Writes `ADMIN-LOG <text>` lines as it goes, and a last `ADMIN-LOG-DONE <json>`.
import { drive, sleep } from "./driver.mjs";

const [url, chrome, workDir, name, password, markup] = process.argv.slice(2);

async function play({ page, evaluate, say, result, errors }) {
  const { writeFileSync } = await import("node:fs");
  const json = JSON.stringify;
  const picture = async (file, whole = true) => {
    await evaluate("document.fonts.ready.then(() => 0)");
    await sleep(150);
    const { data } = await page("Page.captureScreenshot", { format: "png", captureBeyondViewport: whole });
    writeFileSync(`${workDir}/${file}.png`, Buffer.from(data, "base64"));
  };
  const until = async (what, expression) => {
    const began = Date.now();
    while (!(await evaluate(`Boolean(${expression})`).catch(() => false))) {
      if (Date.now() - began > 10_000) {
        await picture("failed");
        throw new Error(`gave up waiting for ${what}`);
      }
      await sleep(30);
    }
    say(what);
  };
  const box = (id) => `document.getElementById("${id}")`;
  const type = async (at, text) => {
    await evaluate(`(() => { const box = ${at}; box.focus(); box.select(); })()`);
    if (text) await page("Input.insertText", { text });
    else await page("Input.dispatchKeyEvent", { type: "keyDown", key: "Delete", code: "Delete", windowsVirtualKeyCode: 46 });
  };
  const press = (at) => evaluate(`${at}.click()`);
  const button = (words) => `[...document.querySelectorAll("button")].find((b) => b.textContent === ${json(words)})`;
  const lines = `[...document.querySelectorAll("table.log tbody tr")]`;
  const has = (words) => `${lines}.some((tr) => tr.cells[3].textContent.includes(${json(words)}))`;
  const fits = (what) => until(`${what} within the width`, "document.documentElement.scrollWidth <= innerWidth");
  const card = (title) => `[...document.querySelectorAll(".card")].find((c) => c.querySelector("h2")?.textContent === ${json(title)})`;

  for (const [width, height] of [[1360, 900], [390, 844]]) {
    await page("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: width < 500 });
    await page("Page.navigate", { url: `${url}/?${width}#log` });
    if (width === 1360) {
      await until("the sign-in", box("user"));
      await type(box("user"), name);
      await type(box("pass"), password);
      await press(button("Sign in"));
    }
    await until("a line that is markup as text", `${lines}.some((tr) => tr.cells[3].textContent === ${json(markup)})`);
    if (await evaluate(`document.querySelectorAll('img[src="x"]').length || document.title === "taken"`)) {
      throw new Error("a line was read as markup");
    }
    await until("a script's error", has("attempt to index nil"));
    await until("a new line at the top", `${lines}[0].cells[3].textContent === "tick"`);
    await fits("the log");
    await picture(`log-${width}`);

    await press(button("Pause"));
    const held = await evaluate(`${lines}.length`);
    await sleep(2500);
    if ((await evaluate(`${lines}.length`)) !== held) throw new Error("lines came while it was paused");
    await press(button("Continue"));
    await until("what came meanwhile", `${lines}.length > ${held}`);

    await press(button("Errors"));
    await until("errors alone", `${lines}.length && ${lines}.every((tr) => tr.cells[1].textContent === "Error")`);
    await press(button("Scripts"));
    await until("scripts alone", `${has("Race 22")} && ${lines}.every((tr) => tr.cells[2].textContent.startsWith("Server "))`);
    await press(button("All"));
    await type(box("find"), "QUIC NOTHING HAS THIS");
    await until("nothing found", `!${lines}.length && document.querySelector(".log-note").textContent.startsWith("Nothing of that")`);
    await type(box("find"), "877 lap");
    await until("a line by its words", `${lines}.length === 1 && ${has("took longer")}`);
    await type(box("find"), "");
    await until("all of them again", has("Race 22"));
    await evaluate(`(() => { const s = ${box("writer")}; s.value = "coordinator"; s.dispatchEvent(new Event("change")); })()`);
    await until("the coordinator's alone", `${lines}.length && ${lines}.every((tr) => tr.cells[2].textContent === "Coordinator")`);

    await press(`document.querySelector('nav a[href="#performance"]')`);
    await until("the charts", `${card("CPU")}?.querySelectorAll("path.line").length === 3 && ${card("Slowest step")}.querySelector("path.area")`);
    await until("what is true now", `${card("Now")}.textContent.includes("Server 1") && ${card("Now")}.textContent.includes("ms")`);
    await until("a gap", `${card("Slowest step")}.querySelector("path.line").getAttribute("d").split("M").length > 2`);
    await fits("the charts");
    await picture(`performance-${width}`);
    // The pointer, or a finger, on the first chart.
    await evaluate(`${card("CPU")}.scrollIntoView({ block: "center" })`);
    const at = await evaluate(`(() => { const r = ${card("CPU")}.querySelector(".plot").getBoundingClientRect(); return [r.left + r.width * 0.7, r.top + 60]; })()`);
    if (width > 500) await page("Input.dispatchMouseEvent", { type: "mouseMoved", x: at[0], y: at[1] });
    else await page("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: at[0], y: at[1] }] });
    const tip = `${card("CPU")}.querySelector(".tip")`;
    await until("the values there", `!${tip}.hidden && /%.*fra-1/.test(${tip}.textContent)`);
    // Of what shows alone: for the whole page Chrome resizes it, which takes the pointer off.
    await picture(`tooltip-${width}`, false);
    if (width < 500) await page("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await evaluate(`${card("Memory")}.querySelector(".plot").focus()`);
    for (const key of ["End", "ArrowLeft", "Home", "ArrowRight"]) await page("Input.dispatchKeyEvent", { type: "keyDown", key });
    await until("the values by the keys", `/GB/.test(${card("Memory")}.querySelector(".tip").textContent) && ${card("Memory")}.querySelector("[role=status]").textContent`);
    await press(`${card("CPU")}.querySelector(".as-what")`);
    await until("the same as a table", `${card("CPU")}.querySelectorAll(".as-table tbody tr").length > 100`);
    await fits("the table");
    await picture(`table-${width}`);
    await evaluate(`(() => { const s = ${box("of")}; s.value = "servers"; s.dispatchEvent(new Event("change")); })()`);
    await until("the game servers", `${card("Slowest step")}.querySelector(".legend").textContent.includes("Server 14")`);
    await press(button("7 days"));
    await until("a week", `/(Mon|Tue|Wed|Thu|Fri|Sat|Sun)/.test(${card("Memory")}.querySelector(".times").textContent)`);
    await fits("the week");
    await picture(`servers-${width}`);
  }
  // The axis of what is counted has whole numbers alone, few as they may be.
  const wanted = { 0: [0, 1], 1: [0, 1], 2: [0, 1, 2], 3: [0, 1, 2, 3], 6: [0, 2, 4, 6], 12: [0, 5, 10, 15], 99: [0, 20, 40, 60, 80, 100] };
  for (const [most, marks] of Object.entries(wanted)) {
    const expression = `import("./chart.js").then((m) => JSON.stringify(m.marks(${most}, true)))`;
    const drawn = (await page("Runtime.evaluate", { expression, awaitPromise: true })).result.value;
    if (drawn !== json(marks)) throw new Error(`an axis to ${most} is marked ${drawn}`);
  }
  if (errors.length) throw new Error(errors.join(" | "));
  result.played = true;
}

await drive("ADMIN-LOG", chrome, workDir, play);
