// The login screen, where the native player shows its own: the ways the game lets its
// players log in, over the loading screen. The Steam and Google buttons are the ones each
// provider gives out for this, shown as they are; see `assets/signin/SOURCES.md`.

/** Makes the login screen. `ways` has a field for each way the game has, `notice` says why
 * the last try failed, and the promise is of what the player chose. */
export function loginScreen(title) {
  const box = document.getElementById("login");
  const at = (id) => document.getElementById(`login-${id}`);
  const form = at("form");
  // A provider's page is not shown inside another site's: there it needs a tab of its own.
  const framed = window.top !== window.self;
  at("title").textContent = title;
  let registering = false;
  let choose = () => {};
  const lay = () => {
    at("name").hidden = !registering;
    at("name").required = registering;
    at("submit").textContent = registering ? "Register" : "Login";
    at("other").textContent = registering ? "Back" : "Register";
    at("password").autocomplete = registering ? "new-password" : "current-password";
    at("others").hidden = registering;
  };
  at("other").addEventListener("click", () => {
    registering = !registering;
    lay();
    at("email").focus();
  });
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    choose({
      way: registering ? "register" : "email",
      email: at("email").value,
      name: at("name").value,
      password: at("password").value,
    });
  });
  for (const way of ["steam", "google", "guest"]) {
    at(way).addEventListener("click", () => choose({ way }));
  }
  return (ways, notice) =>
    new Promise((resolve) => {
      const away = framed && (ways.steam || ways.google);
      const has = { ...ways, steam: ways.steam && !framed, google: ways.google && !framed };
      form.hidden = !has.email;
      for (const way of ["steam", "google", "guest"]) at(way).hidden = !has[way];
      at("or").hidden = !has.email || !(has.steam || has.google || has.guest);
      at("tab").hidden = !away;
      at("tab").href = location.href;
      at("notice").textContent = notice;
      lay();
      box.hidden = false;
      if (has.email) at(notice ? "password" : "email").focus();
      choose = (choice) => {
        choose = () => {};
        box.hidden = true;
        at("password").value = "";
        resolve(choice);
      };
    });
}

/** Asks a guest whether to delete their account, over the game. `erase` deletes it, and is
 * refused with why it could not. The promise is of whether it was deleted. An account the
 * player logs in to is deleted on the page of the game's server. */
export function deleteScreen(erase) {
  const box = document.getElementById("delete-account");
  const at = (id) => document.getElementById(`delete-${id}`);
  const say = (words) => { at("notice").textContent = words; };
  say("");
  box.hidden = false;
  at("keep").focus();
  return new Promise((resolve) => {
    const done = (deleted) => {
      box.hidden = true;
      resolve(deleted);
    };
    at("keep").onclick = () => done(false);
    at("sure").onclick = async () => {
      at("sure").disabled = at("keep").disabled = true;
      try {
        await erase();
        done(true);
      } catch (why) {
        say(String(why?.message ?? why));
      }
      at("sure").disabled = at("keep").disabled = false;
    };
  });
}
