// The admin panel's Overview, Game servers and Players screens, driven over Chrome's DevTools
// protocol at a computer's and a phone's width, while six play of whom two have names that are
// markup: an announcement, a kick, a ban with its words and its end, and a server started,
// drained and stopped.
//
// Usage: node admin-running.mjs <panel url> <chrome> <work folder> <name> <password>
//
// Writes `ADMIN <text>` lines as it goes, and a last `ADMIN-DONE <json>`.
import { drive, sleep } from "./driver.mjs";

const [url, chrome, workDir, name, password] = process.argv.slice(2);
const IMAGE = `<img src=x onerror="document.title='taken'">`;
const CELL = `</td><script>document.title='taken'</script>`;

async function play({ page, evaluate, say, result, errors }) {
  const { writeFileSync } = await import("node:fs");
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
  const quoted = (text) => JSON.stringify(text);
  const press = (at) => evaluate(`${at}.click()`);
  const button = (words, within = "main") => `[...document.querySelectorAll(${quoted(`${within} button`)})].find((b) => b.textContent === ${quoted(words)})`;
  const shows = (words, within = "main") => `document.querySelector(${quoted(within)})?.textContent.includes(${quoted(words)})`;
  const box = (label) => `document.getElementById([...document.querySelectorAll("dialog label")].find((l) => l.textContent === ${quoted(label)}).htmlFor)`;
  const type = async (at, text) => {
    await evaluate(`(() => { const box = ${at}; box.focus(); box.select(); })()`);
    await page("Input.insertText", { text });
  };
  const choose = (at, value) => evaluate(`(() => { const box = ${at}; box.value = ${quoted(value)}; box.dispatchEvent(new Event("change", { bubbles: true })); })()`);
  // The whole page, however long.
  const picture = async (file) => {
    await evaluate("document.fonts.ready.then(() => 0)");
    await sleep(150);
    const { data } = await page("Page.captureScreenshot", { format: "png", captureBeyondViewport: true });
    writeFileSync(`${workDir}/${file}.png`, Buffer.from(data, "base64"));
  };
  const fits = (what) => until(`${what} within the width`, "document.documentElement.scrollWidth <= innerWidth");
  const go = async (tab, title) => {
    await press(`document.querySelector('nav a[href="#${tab}"]')`);
    await until(title, `document.querySelector("main h1").textContent === ${quoted(title)}`);
  };
  // Presses the dialog's own button, and waits for what the page says then.
  const confirm = async (action, said) => {
    await press(button(action, "dialog"));
    await until(said, `!document.querySelector("dialog") && ${shows(said, ".toast")}`);
  };
  const safe = async () => {
    if (await evaluate(`document.querySelectorAll('img[src="x"], main script').length || document.title === "taken"`)) {
      throw new Error("a name was read as markup");
    }
  };

  // The two who are kicked and banned, one of each at each width.
  const turns = [[1360, 900, IMAGE, "rider_3"], [390, 844, CELL, "rider_4"]];
  for (const [width, height, kicked, banned] of turns) {
    await page("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: width < 500 });
    await page("Page.navigate", { url });
    await until(`the sign-in at ${width}`, `document.getElementById("user")`);
    await type(`document.getElementById("user")`, name);
    await type(`document.getElementById("pass")`, password);
    await press(button("Sign in", "body"));

    await until("the servers of the game", `${shows("Memory")} && ${shows(" of 4")}`);
    await until("how busy the machine is", shows("CPU"));
    await until("who played over a day", `document.querySelector("main .plot path.area")?.getAttribute("d") && ${shows("Most at once: 40, ")}`);
    await until("today's sales", `${shows("1 order")} && ${shows("$3.00")}`);
    await until("steps a second", `[...document.querySelectorAll("main td.right")].some((c) => Number(c.textContent) > 1)`);
    await fits("the overview");
    await safe();
    await picture(`overview-${width}`);
    await press(button("Announce to players"));
    await type(box("What they read"), IMAGE);
    await picture(`announce-${width}`);
    await confirm("Announce", "Shown on 2 game servers.");
    await until("the announcement among what happened", shows(`Announced to all players: "${IMAGE}"`, ".events"));
    await safe();

    await go("players", "Players");
    await until("who plays", `${shows(kicked)} && ${shows("Guest key", "table")} && ${shows(" ms", "table")}`);
    await fits("who plays");
    await press(button(kicked));
    await until("the one chosen", `document.querySelector("#player h2").textContent === ${quoted(kicked)} && ${shows("First joined", "#player")}`);
    await safe();
    await picture(`players-${width}`);
    await press(button("Kick", "#player"));
    await type(box("What they are told"), "Enough <b>now</b>");
    await picture(`kick-${width}`);
    await confirm("Kick player", `${kicked} was disconnected.`);
    await until("they are out", shows("Not playing", "#player"));

    await press(button(banned));
    await until("the other chosen", `document.querySelector("#player h2").textContent === ${quoted(banned)}`);
    await press(button("Ban", "#player"));
    await choose(box("For how long"), "168");
    await type(box("What they are told"), "Be <i>kind</i>");
    await type(box("Private note"), "The third <b>time</b>");
    await until("what banning an address does", shows("It shuts out everyone behind the same address, and lasts 30 days at most.", "dialog"));
    await press(`document.querySelector("dialog input[type=checkbox]")`);
    await fits("the ban");
    await picture(`ban-${width}`);
    await confirm("Ban player", `${banned} is banned, and 192.0.2.7 with them. They were disconnected.`);
    await press(button("Banned"));
    await until("the banned", `${shows("Be <i>kind</i>", "table")} && ${shows("The third <b>time</b>", "#player")}`);
    await fits("the banned");
    await picture(`banned-${width}`);
    await press(button("Lift the ban", "#player"));
    await confirm("Lift the ban", `${banned} may join again.`);
    await until("nobody banned", shows("Nobody to show."));
    await press(button("Everyone"));
    await until("everyone", `${shows(IMAGE, "table")} && ${shows("rider_7", "table")}`);
    await type(`document.getElementById("find")`, "rider_7");
    await until("the one searched for", `document.querySelectorAll("main tbody tr").length === 1 && ${shows("rider_7", "table")}`);
    await fits("everyone");
    await safe();
    await picture(`everyone-${width}`);

    await go("servers", "Game servers");
    await until("the servers", shows("Slowest step", "#server"));
    await fits("the servers");
    await safe();
    await picture(`servers-${width}`);
    await press(button("Start a server"));
    await confirm("Start", "is running.");
    await until("it among the others", `document.querySelector("tr.chosen .opens")?.textContent === document.querySelector("#server h2").textContent && ${shows("Nobody", "#server")}`);
    await press(button("Stop now", "#server"));
    await until("how many play on it", shows("Nobody is playing on it.", "dialog"));
    await type(box("What they are told"), "Over");
    await picture(`stop-${width}`);
    await confirm("Stop the server", "is stopping.");
    // The first is drained at each width; the one of the width before is empty by now.
    await press(`document.querySelector("main tbody tr .opens")`);
    await press(button("Drain", "#server"));
    await until("who plays on", `${shows("playing on it.", "dialog")} && !${shows("Nobody is", "dialog")}`);
    await confirm("Drain", "takes no more players.");
    await until("it drains", shows("Draining", "#server"));
    await picture(`draining-${width}`);

    // From a player to what they have saved and bought; and an edit that kicks them first.
    const rider = width < 500 ? "rider_6" : "rider_5";
    await go("players", "Players");
    await until(rider, button(rider));
    await press(button(rider));
    await until("what they spent", `document.querySelector("#player h2").textContent === ${quoted(rider)} && ${shows("$3.00", "#player")} === ${rider === "rider_5"}`);
    await press(`[...document.querySelectorAll("#player a")].find((a) => a.textContent === "Purchases")`);
    await until("their purchases", `document.getElementById("find")?.value === ${quoted(rider.slice(-1))} && (${shows("$3.00", "table")} ?? false) === ${rider === "rider_5"}`);
    await evaluate("history.back()");
    await until("the player again", `document.querySelector("#player h2")?.textContent === ${quoted(rider)}`);
    await press(`[...document.querySelectorAll("#player a")].find((a) => a.textContent === "Saved data")`);
    await until("what they saved", button("Edit"));
    await press(button("Edit"));
    await until("the offer to kick them", button("Kick and save"));
    await type(`document.getElementById("value")`, `{ "coins": 9 }`);
    await fits("the edit");
    await picture(`edit-${width}`);
    await press(button("Kick and save"));
    await type(`document.querySelector("dialog input[type=password]")`, password);
    await confirm("Kick and save", "Saved.");
    await until("the new value", shows('"coins": 9', "pre"));
    await press(button("Erase"));
    await type(`document.querySelector("dialog input[type=password]")`, password);
    await confirm("Erase", "Erased.");
    await press(`document.getElementById("sign-out")`);
    await until("signed out", `document.getElementById("user")`);
  }
  if (errors.length) throw new Error(errors.join(" | "));
  result.played = true;
}

await drive("ADMIN", chrome, workDir, play);
