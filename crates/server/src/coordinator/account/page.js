// The page where a player deletes their account. The login it makes is kept in this page
// alone, so that leaving the page ends it, and no other site can use it.
"use strict";

const at = (id) => document.getElementById(id);
const KEPT = "placewright.delete-account";
let token = "";

function notice(text) {
  at("notice").textContent = text;
  at("notice").hidden = text === "";
}

function show(step) {
  for (const id of ["start", "sure", "done"]) at(id).hidden = id !== step;
}

// Asks the game's server, and gives its answer or throws its words.
async function ask(what, body) {
  let answer;
  try {
    answer = await fetch(`/v1/account/${what}`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
      credentials: "omit",
      cache: "no-store",
    });
  } catch {
    throw new Error("The game's server cannot be reached. Try again later.");
  }
  const said = await answer.json().catch(() => ({}));
  if (!answer.ok) throw new Error(said.why || "The game's server could not do that. Try again later.");
  return said;
}

// Does something that asks the server, with the page's buttons off meanwhile.
async function busy(what) {
  const buttons = [...document.querySelectorAll("button")];
  const were = buttons.map((button) => button.disabled);
  for (const button of buttons) button.disabled = true;
  notice("");
  try {
    await what();
  } catch (error) {
    notice(error.message);
  } finally {
    buttons.forEach((button, index) => (button.disabled = were[index]));
  }
}

async function logIn(body) {
  const said = await ask("log-in", body);
  token = said.token;
  at("who").textContent = said.name;
  at("understood").checked = false;
  show("sure");
}

at("log-in")?.addEventListener("submit", (event) => {
  event.preventDefault();
  busy(async () => {
    const password = at("password").value;
    at("password").value = "";
    await logIn({ way: "email", email: at("email").value, password });
  });
});

for (const way of ["steam", "google"]) {
  at(way)?.addEventListener("click", () =>
    busy(async () => {
      const back = `${location.origin}/delete-account`;
      const { address, challenge } = await ask("trip", { way, back });
      sessionStorage.setItem(KEPT, JSON.stringify({ way, back, challenge }));
      location.assign(address);
    }),
  );
}

at("understood").addEventListener("change", () => {
  at("delete").disabled = !at("understood").checked;
});

at("delete").addEventListener("click", () =>
  busy(async () => {
    await ask("delete", { token });
    token = "";
    show("done");
  }),
);

at("cancel").addEventListener("click", () =>
  busy(async () => {
    const ended = token;
    token = "";
    show("start");
    await ask("log-off", { token: ended });
  }),
);

// Back from Steam's or Google's page: what it sent is taken out of the address at once.
const sent = (location.search || location.hash).slice(1);
if (sent !== "") {
  history.replaceState(null, "", location.pathname);
  let trip = null;
  try {
    trip = JSON.parse(sessionStorage.getItem(KEPT));
    sessionStorage.removeItem(KEPT);
  } catch {
    // A page that may keep nothing never left for one.
  }
  if (trip) busy(() => logIn({ ...trip, sent }));
}
