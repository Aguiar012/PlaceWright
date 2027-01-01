// The restart of the game, for every screen that offers it. Its routes are in
// src/screens/restart.rs.
import { askPassword, busy, button, el, lasting, put, read, Refused, select, send, toast, field } from "./lib.js";

const soon = (seconds) => (seconds < 60 ? `${seconds} s` : lasting(seconds));

// Whether a restart is being waited for, which two may ask for at once.
let away = false;

/** Waits until the game has started again, and says how that went. */
async function until(started) {
  if (away) return;
  away = true;
  const note = el("div", { class: "toast lasting", role: "status" }, "The game is restarting. This page comes back by itself.");
  document.body.append(note);
  try {
    // The game servers have up to 40 seconds to stop.
    for (const end = Date.now() + 180_000; Date.now() < end; ) {
      await new Promise((go) => setTimeout(go, 500));
      let now;
      try {
        now = await read("restart", true);
      } catch (error) {
        if (error instanceof Refused && error.status !== 401) continue;
        throw error;
      }
      if (now.started === started) continue;
      const why = now.restarted?.failed;
      toast(why ? `The server could not start with the new settings, and went back to those before. Settings says why.` : "The game has restarted.", why ? "bad" : "");
      return;
    }
    toast("The server does not answer. Look at it on its machine.", "bad");
  } catch (error) {
    if (!(error instanceof Refused)) throw error;
  } finally {
    note.remove();
    away = false;
  }
}

/** The button that restarts the game and, while a restart is coming, calls it off. `page` is
 * the screen's. */
export function restartButton(page, kind = "quiet-danger") {
  const ask = async () => {
    const { started } = await read("restart");
    const warn = select([[0, "At once"], [60, "In 1 minute"], [300, "In 5 minutes"], [900, "In 15 minutes"]], 0);
    let given = null;
    const did = await askPassword({
      title: "Restart the game",
      words: "Everyone who is playing is disconnected, and may join again once it has started. What they saved is kept. With a wait, players are told first.",
      inside: [field("When", warn)],
      action: "Restart the game",
      kind: "danger",
    }, async (password) => {
      given = await send("restart", { password, warn: Number(warn.value) });
    });
    if (!did) return;
    stop.now();
    if (given.restarts_in === 0) return until(started);
    toast(`The game restarts in ${soon(given.restarts_in)}. ${given.warned ? "Players have been told." : "Players could not be told: this server cannot send them a message yet."}`);
  };
  const off = async () => {
    await send("restart/call-off");
    toast("The restart is called off.");
    stop.now();
  };
  const begin = button("Restart game", ask, kind);
  const words = el("span");
  const call = el("button", { type: "button", class: "button", hidden: true, click: () => busy(call, off) }, words);
  let coming = null;
  const stop = page.watch("restart", (now) => {
    const counting = now.restarts_in !== null;
    begin.hidden = counting;
    call.hidden = !counting;
    if (counting) put(words, `Call off the restart in ${soon(now.restarts_in)}`);
    coming = counting ? now.started : null;
  }, (error) => {
    // One that was coming has begun.
    if (coming === null || error.status === 401) return;
    const started = coming;
    coming = null;
    until(started);
  });
  return el("span", { class: "restart" }, begin, call);
}
