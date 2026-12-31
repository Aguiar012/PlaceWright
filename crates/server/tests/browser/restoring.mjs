// The browser client after its graphics device was lost, driven over Chrome's DevTools
// protocol: the device let go of by the page, and then taken with Chrome's own graphics
// process, which ends as it does in a browser that is short of memory. The game goes on each
// time and its picture comes back the same. Lost again and again, the page says so in words.
//
// Usage: node restoring.mjs <coordinator url> <chrome> <work folder>
//
// Writes `RESTORING <text>` lines as it goes, and a last `RESTORING-DONE <json>`.
import { drive, own, sleep } from "./driver.mjs";
import { readFileSync } from "node:fs";

const [url, chrome, workDir] = process.argv.slice(2);
const SIZE = { width: 640, height: 360, deviceScaleFactor: 1, mobile: false };

async function play({ page, browser, evaluate, waitFor, screenshot, printed, errors, say, result }) {
  await page("Emulation.setDeviceMetricsOverride", SIZE);
  await page("Page.navigate", { url: `${url}/?join` });
  const { user } = await waitFor("the join", (s) => s.joined && own(s), 45_000);
  const until = async (what, expression, ms = 20_000) => {
    const began = Date.now();
    while (!(await evaluate(expression))) {
      if (Date.now() - began > ms) throw new Error(`gave up waiting for ${what}: ${printed.slice(-5).join(" | ")}`);
      await sleep(20);
    }
  };
  const seen = "window.placewright.loaded === true && !document.getElementById('loading')";
  await until("the game", seen);
  // The place's script stands everything still before it first counts its steps.
  const steps = () => printed.filter((line) => line.startsWith("steps")).length;
  while (steps() < 3) await sleep(100);
  await sleep(1500);
  const before = await screenshot("before.png");
  // How many pixels of two pictures are plainly not the same.
  const apart = async (one, other) => {
    const of = (file) => `data:image/png;base64,${readFileSync(file).toString("base64")}`;
    const { result: value } = await page("Runtime.evaluate", {
      returnByValue: true, awaitPromise: true,
      expression: `(async () => {
        const load = async (src) => {
          const image = new Image();
          image.src = src;
          await image.decode();
          const canvas = document.createElement("canvas");
          [canvas.width, canvas.height] = [image.width, image.height];
          const to = canvas.getContext("2d");
          to.drawImage(image, 0, 0);
          return to.getImageData(0, 0, image.width, image.height).data;
        };
        const [a, b] = [await load("${of(one)}"), await load("${of(other)}")];
        let apart = 0;
        for (let at = 0; at < a.length; at += 4) {
          if ([0, 1, 2].some((c) => Math.abs(a[at + c] - b[at + c]) > 24)) apart++;
        }
        return apart;
      })()`,
    });
    return value.value;
  };

  const lose = async (name, how) => {
    const [losses, ran] = [await evaluate("window.placewright.losses"), steps()];
    await how();
    await until(`the loss by ${name}`, `window.placewright.losses > ${losses}`);
    result.words = await evaluate("document.getElementById('loading-text').textContent");
    await until(`the picture after ${name}`, seen);
    while (steps() < ran + 3) await sleep(50);
    await waitFor(`the game after ${name}`, (s) => s.joined && s.user === user && own(s), 5000);
    result[name] = await apart(before, await screenshot(`after-${name}.png`));
    say(`after ${name} ${result[name]} pixels are not as they were: ${printed.filter((line) => line.includes("made again in")).at(-1)}`);
  };
  await lose("page", () => evaluate("window.placewright.loseGraphics()"));
  await lose("process", () => browser("Browser.crashGpuProcess").catch(() => {}));
  await lose("third", () => evaluate("window.placewright.loseGraphics()"));

  // Once more within the minute, and it is given up.
  await evaluate("window.placewright.loseGraphics()");
  await until("the fault", "window.placewright.error !== null");
  result.fault = await evaluate("document.getElementById('loading-text').textContent");
  result.title = await evaluate("document.getElementById('loading-title').textContent");
  await screenshot("fault.png");
  say(`given up: ${result.title}: ${result.fault}`);
  if (errors.length !== 1) throw new Error(`console errors: ${errors.join(" | ")}`);
  errors.length = 0;
}

drive("RESTORING", chrome, workDir, play).then(() => process.exit(0));
