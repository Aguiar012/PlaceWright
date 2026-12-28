// The relay: what takes the payments of a game played on the player's own machine. It
// holds the provider's secret, which no player may have, and answers three calls. Its
// protocol is in .claude/docs/design/purchase-relay.md.
//
// It is the same on every host. A host's own file (cloudflare.mjs, deno.mjs) gives it its
// secrets and its way out; `provider.mjs` is the module of the payment provider, and
// `list.mjs`, which the wizard writes, is what the game sells and for how much.

/// The version of the protocol.
export const PROTOCOL = 1;

/// What is signed begins so, so that a signature is good for nothing else.
const SIGNED = "placewright-receipt-1.";

/// The most bytes of a request.
const LARGEST = 2048;

const ITEM = /^(product|pass)\/[1-9][0-9]{0,18}$/;
const ORDER = /^[0-9]{1,20}\/-?[0-9]{1,19}\/[0-9a-f]{32}$/;
const PAYMENT = /^[A-Za-z0-9-]{1,64}$/;
// The player's own machine, where the game listens for the browser to come back.
const BACK = /^http:\/\/127\.0\.0\.1:[0-9]{1,5}\/[A-Za-z0-9/_-]{0,64}$/;

const say = (status, body) =>
  new Response(JSON.stringify(body), {
    status,
    headers: {
      "Content-Type": "application/json",
      "Cache-Control": "no-store",
      "X-Content-Type-Options": "nosniff",
    },
  });

/// What the caller did wrong, with the status it is told.
class Refused extends Error {
  constructor(status, why) {
    super(why);
    this.status = status;
  }
}

const base64url = (bytes) =>
  btoa(String.fromCharCode(...bytes))
    .replaceAll("+", "-")
    .replaceAll("/", "_")
    .replaceAll("=", "");

/// Signs what a receipt says with the relay's private key, a JSON Web Key.
export async function sign(jwk, said) {
  const key = await crypto.subtle.importKey("jwk", jwk, { name: "Ed25519" }, false, ["sign"]);
  const text = new TextEncoder();
  const body = base64url(text.encode(JSON.stringify(said)));
  const signature = await crypto.subtle.sign("Ed25519", key, text.encode(SIGNED + body));
  return `${body}.${base64url(new Uint8Array(signature))}`;
}

async function asked(request) {
  if (Number(request.headers.get("Content-Length") ?? 0) > LARGEST) {
    throw new Refused(413, "too long");
  }
  const text = await request.text();
  if (text.length > LARGEST) throw new Refused(413, "too long");
  let said;
  try {
    said = JSON.parse(text);
  } catch {
    said = null;
  }
  if (said === null || typeof said !== "object") throw new Refused(400, "not JSON");
  return said;
}

function matching(said, name, shape) {
  const given = said[name];
  if (typeof given !== "string" || !shape.test(given)) throw new Refused(400, `no ${name}`);
  return given;
}

/// The relay of a game: gives what answers a request.
///
/// - `list` is what `list.mjs` says.
/// - `open` is the provider's module's.
/// - `secret` gives a secret of the host's by its name.
/// - `ask` is `fetch`.
export function relay({ list, open, secret, ask }) {
  const provider = open({ settings: list.settings, secret, ask });
  const key = () => JSON.parse(secret("RECEIPT_KEY"));

  /// The order and the item a request names: of this game, and on its list.
  const ordered = (said) => {
    const order = matching(said, "order", ORDER);
    if (order.split("/")[0] !== list.game) throw new Refused(404, "another game's");
    const item = matching(said, "item", ITEM);
    return { order, item };
  };

  const begin = async (said) => {
    const { order, item } = ordered(said);
    if (!Object.hasOwn(list.items, item)) throw new Refused(404, "not for sale");
    const { name, amount } = list.items[item];
    const { currency } = list;
    const back = said.back === undefined ? undefined : matching(said, "back", BACK);
    // What it costs is the list's to say. The game is told, to see that its player was
    // shown the same.
    const begun = await provider.begin({ order, item, name, amount, currency, back });
    return { ...begun, amount, currency };
  };

  const look = async (said) => {
    const { order, item } = ordered(said);
    const payment = matching(said, "payment", PAYMENT);
    const found = await provider.look({ order, item, payment });
    if (found.state !== "paid") return found;
    const { taken, amount, currency } = found;
    const [game, player] = order.split("/");
    const receipt = { game, player, order, item, payment, taken, amount, currency };
    return { state: "paid", receipt: await sign(key(), receipt) };
  };

  const about = async () => {
    const said = {
      relay: PROTOCOL,
      game: list.game,
      version: list.version,
      provider: list.provider,
      key: key().x,
      ready: true,
    };
    try {
      await provider.check();
    } catch (error) {
      said.ready = false;
      said.why = error.isTold ? error.message : "it did not work";
    }
    return said;
  };

  const routes = { "GET /": about, "POST /orders": begin, "POST /look": look };

  return async (request) => {
    const route = routes[`${request.method} ${new URL(request.url).pathname}`];
    if (!route) return say(404, { error: "nothing is here" });
    try {
      return say(200, await route(request.method === "POST" ? await asked(request) : undefined));
    } catch (error) {
      if (error instanceof Refused) return say(error.status, { error: error.message });
      // The provider's trouble, in its module's words, which name no secret.
      return say(502, { error: error.isTold ? error.message : "it did not work" });
    }
  };
}
