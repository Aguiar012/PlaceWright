// The admin panel's screens of saved data and purchases, driven over Chrome's DevTools
// protocol at a computer's and a phone's width: a player whose name is markup, an edit that
// the game saves over meanwhile, an older version put back, the stores, and the history.
//
// Usage: node admin-data.mjs <panel url> <chrome> <work folder> <name> <password> <markup>
//
// Writes `ADMIN-DATA <text>` lines as it goes, and a last `ADMIN-DATA-DONE <json>`.
import { drive, sleep } from "./driver.mjs";

const [url, chrome, workDir, name, password, markup] = process.argv.slice(2);

async function play({ page, evaluate, say, result, errors }) {
  const { writeFileSync } = await import("node:fs");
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
  const json = JSON.stringify;
  const box = (id) => `document.getElementById("${id}")`;
  const type = async (at, text) => {
    await evaluate(`(() => { const box = ${at}; box.focus(); box.select(); })()`);
    await page("Input.insertText", { text });
  };
  const press = (at) => evaluate(`${at}.click()`);
  const button = (words) => `[...document.querySelectorAll("button")].find((b) => b.textContent === ${json(words)} && !b.closest("dialog"))`;
  const pick = (words) => `[...document.querySelectorAll(".pick")].find((b) => b.textContent.includes(${json(words)}))`;
  const shows = (words) => `document.querySelector("main").textContent.includes(${json(words)})`;
  const picture = async (file) => {
    await evaluate("document.fonts.ready.then(() => 0)");
    await sleep(150);
    const { data } = await page("Page.captureScreenshot", { format: "png", captureBeyondViewport: true });
    writeFileSync(`${workDir}/${file}.png`, Buffer.from(data, "base64"));
  };
  const fits = (what) => until(`${what} within the width`, "document.documentElement.scrollWidth <= innerWidth");
  const confirm = async () => {
    await until("the password asked for", `document.querySelector("dialog[open] input[type=password]")`);
    await type(`document.querySelector("dialog input[type=password]")`, password);
    await press(`document.querySelector("dialog button[type=submit]")`);
    await until("the dialog gone", `!document.querySelector("dialog")`);
  };
  const isText = async () => {
    if (await evaluate(`document.querySelectorAll('img[src="x"]').length || document.title === "taken"`)) {
      throw new Error("something was read as markup");
    }
  };
  const value = `document.querySelector("pre.value")?.textContent`;

  for (const [width, height] of [[1360, 900], [390, 844]]) {
    await page("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: width < 500 });
    await page("Page.navigate", { url: `${url}/?${width}#data` });
    if (width === 1360) {
      await until("the sign-in", box("user"));
      await type(box("user"), name);
      await type(box("pass"), password);
      await press(button("Sign in"));
    }

    // ---- A player's data
    await until(`the players at ${width}`, pick(markup));
    await type(box("player"), "onerror");
    await until("one player found", `${shows("Players found")} && document.querySelectorAll(".pick").length === 1`);
    await press(pick(markup));
    await until("their first entry open", `${value}?.includes('"equipped": "Rally"')`);
    await until("a value that is markup as text", `${value}.includes(${json(json(markup))})`);
    await until("its older versions", `document.querySelectorAll(".version").length >= 3`);
    await isText();
    await fits("an entry");
    await picture(`data-${width}`);

    // The edits are to another entry, so the first is the same at each width.
    await press(pick("Settings"));
    await until("another entry open", `${value} && !${value}.includes("equipped") && ${button("Edit")}`);
    await press(button("Edit"));
    await until("the editor", box("value"));
    await type(box("value"), "{\n  \"coins\": }");
    await press(button("Save"));
    await until("the password asked for", `document.querySelector("dialog[open] input[type=password]")`);
    await type(`document.querySelector("dialog input[type=password]")`, password);
    await press(`document.querySelector("dialog button[type=submit]")`);
    await until("what is no JSON refused", `document.querySelector("dialog .fault").textContent.startsWith("Line 2")`);
    await picture(`refused-${width}`);
    await press(`document.querySelector("dialog button[type=button]")`);
    await until("the editor still there", `!document.querySelector("dialog") && ${box("value")}.value.includes("coins")`);

    // The game saves meanwhile, which another request stands in for.
    await evaluate(`(async () => {
      const key = document.querySelector(".entry-head code").textContent;
      const at = { ordered: false, store: "Settings", scope: "global", key };
      const now = await (await fetch("/v1/admin/data/entry?" + new URLSearchParams(at))).json();
      const body = { password: ${json(password)}, at, version: now.latest.version, value: '{"coins":${width}}' };
      const done = await fetch("/v1/admin/data/save", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
      window.meanwhile = done.status;
    })()`);
    await until("a save meanwhile", "window.meanwhile === 200");
    await type(box("value"), "{\n  \"coins\": 9\n}");
    await press(button("Save"));
    await confirm();
    await until("the newer value shown", `document.getElementById("newer")?.textContent.includes("${width}")`);
    await until("when it was saved", `document.querySelector(".entry-head .note").textContent.endsWith(", ${`{"coins":${width}}`.length} bytes")`);
    await until("what was typed kept", `${box("value")}.value.includes("9")`);
    await fits("the newer value");
    await picture(`newer-${width}`);
    await press(button("Save"));
    await confirm();
    await until("it saved over the newer", `${shows("Saved.")} && ${value} === ${json('{\n  "coins": 9\n}')}`);

    await press(button("Put back"));
    await until("the older value in the dialog", `document.querySelector("dialog pre")?.textContent.includes("${width}")`);
    await picture(`put-back-${width}`);
    await confirm();
    await until("it put back", `${shows("Put back.")} && ${value}?.includes("${width}")`);

    // ---- By store
    await press(button("Browse the stores"));
    await until("the stores", `${pick("Notes")} && ${pick("BestLaps (ordered)")}`);
    await press(pick("Notes"));
    await until("a key that is markup", pick(markup));
    await press(pick(markup));
    await until("its value", `${value} === ${json(json(markup))}`);
    await isText();
    await picture(`stores-${width}`);
    await press(button("All stores"));
    await until("the stores again", pick("BestLaps (ordered)"));
    await press(pick("BestLaps (ordered)"));
    await until("the greatest first", `document.querySelector(".pick")?.textContent.startsWith("51,002")`);
    await press(pick("48,217"));
    await until("an ordered entry", `${value} === "48217"`);
    await fits("an ordered store");
    await picture(`ordered-${width}`);

    // ---- Purchases
    await press(`document.querySelector('nav a[href="#purchases"]')`);
    await until("the history", `document.querySelectorAll("tbody tr").length === 10`);
    await until("what it comes to", `${shows("$21.00")} && ${shows("has not been given Product 71")}`);
    await until("why one was declined", shows("The card was refused"));
    await isText();
    await fits("the history");
    await picture(`purchases-${width}`);
    await press(button("Declined"));
    await until("the declined alone", `document.querySelectorAll("tbody tr").length === 1`);
    await press(button("Not yet given"));
    await until("those not given", `document.querySelectorAll("tbody tr").length === 1 && ${shows("9WD20418HN")}`);
    await press(button("All"));
    await until("all again", `document.querySelectorAll("tbody tr").length === 10`);
    await type(box("find"), "quillon");
    await until("one player's", `document.querySelectorAll("tbody tr").length === 5`);
  }
  if (errors.length) throw new Error(errors.join(" | "));
  result.played = true;
}

await drive("ADMIN-DATA", chrome, workDir, play);
