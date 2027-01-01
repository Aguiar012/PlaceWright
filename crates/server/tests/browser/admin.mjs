// The admin panel's page, driven over Chrome's DevTools protocol at a computer's and a
// phone's width: a wrong password, the sign-in, each tab, a user name that is markup, a new
// password and the sign-out.
//
// Usage: node admin.mjs <panel url> <chrome> <work folder> <name> <password> <new password>
//
// Writes `ADMIN <text>` lines as it goes, and a last `ADMIN-DONE <json>`.
import { drive, sleep } from "./driver.mjs";

const [url, chrome, workDir, name, password, other] = process.argv.slice(2);
const MARKUP = `<img src=x onerror="document.title='taken'">`;
const TABS = ["overview", "servers", "players", "performance", "log", "purchases", "data", "settings", "access"];

async function play({ page, evaluate, say, result, errors }) {
  const { writeFileSync } = await import("node:fs");
  const until = async (what, expression) => {
    const began = Date.now();
    while (!(await evaluate(`Boolean(${expression})`).catch(() => false))) {
      if (Date.now() - began > 10_000) throw new Error(`gave up waiting for ${what}`);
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
  const button = (words) => `[...document.querySelectorAll("button")].find((b) => b.textContent === ${JSON.stringify(words)})`;
  const shows = (words) => `document.body.textContent.includes(${JSON.stringify(words)})`;
  // The whole page, however long.
  const picture = async (file) => {
    await evaluate("document.fonts.ready.then(() => 0)");
    await sleep(150);
    const { data } = await page("Page.captureScreenshot", { format: "png", captureBeyondViewport: true });
    writeFileSync(`${workDir}/${file}.png`, Buffer.from(data, "base64"));
  };
  // Its icon as a picture, or the initials of a game with none.
  const headed = () => until("the game's icon", `document.querySelector(".icon.initials, img.icon")?.matches(".initials") || document.querySelector("img.icon").naturalWidth > 0`);
  // And in the browser's tab, where a game with none has PlaceWright's.
  const inTab = () => until("the icon in the tab", `document.querySelector('link[rel="icon"]').getAttribute("href") === (document.querySelector("img.icon") ? "/v1/admin/icon" : "logo.svg")`);
  const fits = (what) => until(`${what} within the width`, "document.documentElement.scrollWidth <= innerWidth");

  let [user, now, next] = [name, password, other];
  for (const [width, height, root] of [[1360, 900, "/"], [390, 844, "/admin/"]]) {
    const mobile = width < 500;
    await page("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile });
    await page("Page.navigate", { url: url + root });
    await until(`the sign-in at ${width}`, `${box("user")} && ${shows("Sign in to manage")}`);
    await headed();
    await inTab();
    await fits("the sign-in");
    await until("its font", `document.fonts.check('16px "Wix Madefor Text"')`);
    await picture(`sign-in-${width}`);

    await type(box("user"), user);
    await type(box("pass"), "something else entirely");
    await press(button("Sign in"));
    await until("a wrong password refused", shows("The username or the password is wrong."));
    await picture(`wrong-${width}`);
    await type(box("pass"), now);
    await press(button("Sign in"));
    await until("the heading", `${shows("You are managing the game")} && ${shows("Running")} && ${shows("Up less than a minute")}`);
    await headed();
    for (const tab of TABS) {
      await press(`document.querySelector('nav a[href="#${tab}"]')`);
      const at = `document.querySelector("nav a[aria-current]")`;
      await until(tab, `${at}?.hash === "#${tab}" && document.querySelector("main h1").textContent === ${at}.textContent`);
      await until(`${tab}'s tab in sight`, `(() => {
        const r = ${at}.getBoundingClientRect();
        return r.left >= 0 && r.right <= innerWidth;
      })()`);
    }
    await until("what was done", shows("Set the username and the password"));
    await fits("Admin access");
    await picture(`access-${width}`);

    await type(box("new-name"), MARKUP);
    await type(box("password-now"), now);
    await type(box("new-password"), next);
    // What the page asked by itself just before is refused, as its session ends with the change.
    await evaluate(`(() => {
      const own = window.fetch;
      let changed;
      const change = new Promise((ok) => (changed = ok));
      window.fetch = async (path, options) => {
        if (options.method === "POST") {
          const answer = await own(path, options);
          window.fetch = own;
          setTimeout(changed, 100);
          return answer;
        }
        window.held = true;
        await change;
        setTimeout(() => (window.late = true), 50);
        return new Response('{"error":"Sign in first."}', { status: 401 });
      };
      window.held = window.late = false;
    })()`);
    await until("a question on its way", "window.held");
    await press(button("Change"));
    await until("its late refusal", "window.late");
    await until("the change", shows("Changed. Every other session is signed out."));
    await until("a name that is markup as text", `${box("who")}.textContent === ${JSON.stringify(MARKUP)} && ${shows("Changed the username to <img")}`);
    if (await evaluate(`document.querySelectorAll('img[src="x"]').length || document.title === "taken"`)) {
      throw new Error("the name was read as markup");
    }
    await type(box("allowed"), "203.0.113.0/24");
    await press(button("Save"));
    await until("the password asked for again", `document.querySelector("dialog[open] input[type=password]")`);
    await picture(`again-${width}`);
    await type(`document.querySelector("dialog input")`, next);
    await press(`document.querySelector("dialog button[type=submit]")`);
    await until("a list that shuts its maker out refused", `document.querySelector("dialog .fault").textContent.includes("shut you out")`);
    await press(`document.querySelector("dialog button[type=button]")`);
    await until("the dialog gone", `!document.querySelector("dialog")`);

    // Back to the name there was, so that the next width begins alike.
    await type(box("new-name"), name);
    await type(box("password-now"), next);
    await type(box("new-password"), "");
    await press(button("Change"));
    await until("the name as before", `${box("who")}.textContent === ${JSON.stringify(name)}`);
    await press(box("sign-out"));
    await until("signed out", box("user"));
    await page("Page.reload");
    await sleep(200);
    await until("still signed out", `${box("user")} && !document.querySelector("header")`);
    [now, next] = [next, now];
  }
  if (errors.length) throw new Error(errors.join(" | "));
  result.played = true;
}

await drive("ADMIN", chrome, workDir, play);
