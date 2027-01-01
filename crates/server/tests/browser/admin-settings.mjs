// The admin panel's Settings, driven over Chrome's DevTools protocol at a computer's and a
// phone's width: a change undone, one saved, one that waits for a restart, the restart
// itself, and one that the server cannot start with and undoes.
//
// Usage: node admin-settings.mjs <panel url> <chrome> <work folder> <name> <password> <taken address>
//
// Writes `ADMIN <text>` lines as it goes, and a last `ADMIN-DONE <json>`.
import { drive, sleep } from "./driver.mjs";

const [url, chrome, workDir, name, password, taken] = process.argv.slice(2);

async function play({ page, evaluate, say, result, errors }) {
  const { writeFileSync } = await import("node:fs");
  const until = async (what, expression) => {
    const began = Date.now();
    while (!(await evaluate(`Boolean(${expression})`).catch(() => false))) {
      if (Date.now() - began > 15_000) throw new Error(`gave up waiting for ${what}: ${await evaluate("document.body.innerText")}`);
      await sleep(30);
    }
    say(what);
  };
  const box = (id) => `document.getElementById("${id}")`;
  const type = async (at, text) => {
    await evaluate(`(() => { const box = ${at}; box.focus(); box.select(); })()`);
    await page("Input.insertText", { text });
  };
  const press = (at) => evaluate(`${at}.click()`);
  const button = (words) => `[...document.querySelectorAll("button")].find((b) => b.textContent === ${JSON.stringify(words)} && !b.closest("[hidden]"))`;
  const bar = (words) => `!document.querySelector(".unsaved").hidden && document.querySelector(".unsaved").innerText.includes(${JSON.stringify(words)})`;
  const shows = (words) => `document.body.innerText.includes(${JSON.stringify(words)})`;
  const picture = async (file, whole = true) => {
    await evaluate("document.fonts.ready.then(() => 0)");
    await sleep(150);
    const { data } = await page("Page.captureScreenshot", { format: "png", captureBeyondViewport: whole });
    writeFileSync(`${workDir}/${file}.png`, Buffer.from(data, "base64"));
  };
  const confirm = async (action) => {
    await until("the password asked for again", `document.querySelector("dialog[open] input[type=password]")`);
    await type(`document.querySelector("dialog input[type=password]")`, password);
    await press(`document.querySelector("dialog button[type=submit]")`);
    await until(`${action} confirmed`, `!document.querySelector("dialog")`);
  };

  await page("Page.navigate", { url });
  await until("the sign-in", box("user"));
  await type(box("user"), name);
  await type(box("pass"), password);
  await press(button("Sign in"));
  await until("the panel", `document.querySelector('nav a[href="#settings"]')`);
  let most = 50;
  for (const [width, height] of [[1360, 900], [390, 844]]) {
    await page("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: width < 500 });
    await press(`document.querySelector('nav a[href="#overview"]')`);
    await until("the restart on Overview", button("Restart game"));
    await press(`document.querySelector('nav a[href="#settings"]')`);
    await until(`the settings at ${width}`, `${box("set-max-players")}?.value === "${most}"`);
    await until("within the width", "document.documentElement.scrollWidth <= innerWidth");
    await until("a flag's field held", `${box("set-keep-empty-servers")}.disabled && ${shows("--keep-empty-servers was given when the server was started")}`);

    const chats = await evaluate(`${box("set-chat")}.checked`);
    await type(box("set-max-players"), "12");
    await press(box("set-chat"));
    await until("two changes", bar("2 changes not saved"));
    await press(button("Undo all"));
    await until("them undone", `document.querySelector(".unsaved").hidden && ${box("set-max-players")}.value === "${most}" && ${box("set-chat")}.checked === ${chats}`);

    await type(box("set-max-players"), String(most + 1 - 10 * (most === 50)));
    most = most === 50 ? 41 : most + 1;
    await until("one change", bar(`max-players = ${most}`));
    // What is typed stays while the page reads the file again.
    await sleep(2200);
    await until("it stays", bar("1 change not saved"));
    await picture(`change-${width}`);
    await press(button("Save"));
    await until("it saved", `${shows("Saved.")} && document.querySelector(".unsaved").hidden && ${box("set-max-players")}.value === "${most}"`);

    await press(box("set-chat"));
    await press(button("Save"));
    await until("what waits for a restart", bar("1 change waits for a restart"));
    await press(button("Restart game"));
    await until("the question", "document.querySelector('dialog[open]')");
    await picture(`restart-${width}`, false);
    await confirm("the restart");
    await until("the restart waited for", shows("The game is restarting."));
    await picture(`restarting-${width}`, false);
    await until("the game again", shows("The game has restarted."));
    await until("nothing that waits", `document.querySelector(".unsaved").hidden && !document.querySelector(".toast.lasting")`);
    await press(box("set-chat"));
    await press(button("Save"));
    await until("the chat as before", bar("1 change waits for a restart"));

    await type(box("set-listen"), taken);
    await press(button("Save"));
    await until("a second that waits", bar("2 changes wait for a restart"));
    await press(button("Restart game"));
    await confirm("the second restart");
    await until("why it was undone", `[...document.querySelectorAll("main .toast.bad")].some((t) => t.innerText.includes(${JSON.stringify(taken)}))`);
    await until("the settings before", `${box("set-listen")}.value !== ${JSON.stringify(taken)}`);
    await until("a long path within the width", "document.documentElement.scrollWidth <= innerWidth");
    await picture(`undone-${width}`);

    await type(box("set-admin-origin"), "https://play.example.com");
    await press(button("Save"));
    await until("the words of a panel that moves", shows("From the next restart this panel is at its new address"));
    await press(button("Cancel"));
    await until("the dialog gone", `!document.querySelector("dialog")`);
    await press(button("Undo all"));
  }
  if (errors.length) throw new Error(errors.join(" | "));
  result.played = true;
}

await drive("ADMIN", chrome, workDir, play);
