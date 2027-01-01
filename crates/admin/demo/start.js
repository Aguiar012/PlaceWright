// The panel's page as a demo: a made-up server in this page answers what the page asks, and
// nothing is sent anywhere. It is loaded before page.js, which is the panel's own.
import { Server } from "./server.js";

const API = "/v1/admin/";
const server = new Server();
const own = window.fetch.bind(window);

window.fetch = async (to, options = {}) => {
  if (typeof to !== "string" || !to.startsWith(API)) return own(to, options);
  const [path, query] = to.slice(API.length).split("?");
  // About as long as a server is in answering.
  await new Promise((go) => setTimeout(go, 40 + Math.random() * 60));
  const [status, answer] = server.ask(options.method ?? "GET", path, Object.fromEntries(new URLSearchParams(query)), options.body && JSON.parse(options.body));
  return new Response(JSON.stringify(answer), { status, headers: { "Content-Type": "application/json" } });
};

// Whoever tries it knows no password, so each box that asks for one has it.
function fill() {
  const user = document.getElementById("user");
  if (user && !user.value) user.value = server.login.name;
  for (const box of document.querySelectorAll('input[autocomplete="current-password"]')) {
    if (box.value || (box.dataset.filled && box === document.activeElement)) continue;
    box.dataset.filled = "yes";
    box.value = server.login.password;
  }
}
new MutationObserver(fill).observe(document.body, { childList: true, subtree: true });

document.getElementById("start-over").addEventListener("click", () => location.reload());
