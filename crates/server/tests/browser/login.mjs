// The login screen in a page, driven over Chrome's DevTools protocol: an account made on
// it, the login kept over a reload, Logoff in the core menu, a wrong password, a trip to
// Steam's page and one to Google's that the player gives up, and a guest. The providers'
// pages are answered here, so nothing leaves the machine.
//
// Usage: node login.mjs <coordinator url> <chrome> <work folder>
//
// Writes `LOGIN <text>` lines as it goes, and a last `LOGIN-DONE <json>`.
import { drive, sleep } from "./driver.mjs";

const [url, chrome, workDir] = process.argv.slice(2);

async function play({ page, on, evaluate, waitFor, screenshot, say, result }) {
  const visible = (id) => `document.getElementById("${id}")?.checkVisibility()`;
  const until = async (what, expression) => {
    const began = Date.now();
    // A page on its way elsewhere answers nothing.
    while (!(await evaluate(`Boolean(${expression})`).catch(() => false))) {
      if (Date.now() - began > 45_000) throw new Error(`gave up waiting for ${what}`);
      await sleep(50);
    }
    say(what);
  };
  const press = (id) => evaluate(`document.getElementById("${id}").click()`);
  const type = async (id, text) => {
    await evaluate(`(() => { const box = document.getElementById("${id}"); box.focus(); box.select(); })()`);
    await page("Input.insertText", { text });
  };
  const joined = async () => (await waitFor("the game", (s) => s.joined && s.user > 0 && s.frames > 5, 45_000)).user;
  const notice = (words) => `document.getElementById("login-notice").textContent.includes(${JSON.stringify(words)})`;
  const kept = () => evaluate(`Object.values({ ...localStorage }).filter((text) => text.includes("session ")).length`);

  // Each provider's page sends the player straight back, as one who gives up is.
  const asked = [];
  on("Fetch.requestPaused", ({ requestId, request }) => {
    const to = new URL(request.url);
    asked.push(to);
    const back = to.host === "steamcommunity.com"
      ? `${to.searchParams.get("openid.return_to")}&openid.mode=cancel`
      : `${to.searchParams.get("redirect_uri")}#state=${to.searchParams.get("state")}&error=access_denied`;
    const body = `<script>location.replace(${JSON.stringify(back)})</script>`;
    const responseHeaders = [{ name: "Content-Type", value: "text/html" }];
    page("Fetch.fulfillRequest", { requestId, responseCode: 200, responseHeaders, body: btoa(body) }).catch(() => {});
  });
  const patterns = ["https://steamcommunity.com/*", "https://accounts.google.com/*"];
  await page("Fetch.enable", { patterns: patterns.map((urlPattern) => ({ urlPattern })) });

  await page("Page.navigate", { url: `${url}/?join` });
  await until("the login screen", visible("login-form"));
  for (const way of ["steam", "google", "guest"]) await until(`a ${way} button`, visible(`login-${way}`));
  await until("the buttons' images", `[...document.querySelectorAll("#login img")].every((i) => i.naturalWidth > 0)`);
  await screenshot("login.png");
  await press("login-other");
  await until("a box for the name", visible("login-name"));
  await type("login-email", "ada@example.com");
  await type("login-name", "Ada");
  await type("login-password", "correct horse battery");
  await screenshot("register.png");
  await press("login-submit");
  result.registered = await joined();
  if ((await kept()) !== 1) throw new Error("the login was not kept");

  await page("Page.reload");
  await sleep(500);
  result.reloaded = await joined();
  if (await evaluate(visible("login"))) throw new Error("the login screen came back");
  await until("Logoff in the menu", `!document.getElementById("core-menu-account").hidden`);
  await press("core-menu-button");
  await sleep(300);
  await screenshot("menu.png");
  await until("the player's name in the menu", `document.getElementById("core-menu-player").textContent === "Logged in as Ada"`);
  // Three buttons at the foot, and nothing past its button or the page in a window of any size.
  const inside = `(() => {
    const within = (part, whole) => part.left >= whole.left && part.right <= whole.right && part.top >= whole.top && part.bottom <= whole.bottom;
    const box = (part) => part.getBoundingClientRect();
    const page = { left: 0, top: 0, right: innerWidth, bottom: innerHeight };
    const shown = (part) => part.offsetParent !== null;
    const foot = [...document.querySelectorAll("#core-menu .choices button")].filter(shown);
    const keys = [...document.querySelectorAll("#core-menu kbd")].filter(shown);
    const buttons = [...document.querySelectorAll("#core-menu button")].filter(shown);
    return foot.length === 3 && keys.every((key) => within(box(key), box(key.parentElement)))
      && buttons.every((button) => button.scrollWidth <= button.clientWidth && within(box(button), page));
  })()`;
  for (const [width, height] of [[1280, 720], [640, 480], [360, 640], [640, 340]]) {
    await page("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
    await until(`the menu within ${width} by ${height}`, inside);
    await sleep(200);
    await screenshot(`menu-${width}.png`.replace("640", `640x${height}`));
  }
  await page("Emulation.clearDeviceMetricsOverride");
  await sleep(200);
  await press("core-menu-logoff");
  await until("the login screen after Logoff", visible("login-form"));
  if ((await kept()) !== 0) throw new Error("the login was not forgotten");

  await type("login-email", "ada@example.com");
  await type("login-password", "something else");
  await press("login-submit");
  await until("a refusal", `${visible("login-form")} && ${notice("password is wrong")}`);
  await screenshot("wrong.png");

  for (const way of ["steam", "google"]) {
    const before = asked.length;
    await press(`login-${way}`);
    while (asked.length === before) await sleep(50);
    await until(`back from ${way}`, `${visible("login-form")} && ${notice("not finished")}`);
    if ((await evaluate("location.search + location.hash")) !== "?join") throw new Error("the address was not put back");
  }
  result.steam = asked[0].searchParams.get("openid.realm");
  result.google = asked[1].searchParams.get("client_id");
  await press("login-guest");
  result.guest = await joined();
}

await drive("LOGIN", chrome, workDir, play);
