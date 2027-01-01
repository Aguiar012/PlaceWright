# Purchases

What a game sells for Robux on Roblox it sells for real money here, through `MarketplaceService` and a payment provider of the developer's choice. PayPal is the one there is.

**Proposed:** everything in this doc but these, which are decided:

- Prices are shown as real money and never as Robux or a currency of the game's: a price in Robux times what the developer says one Robux is worth, 0.01 in USD unless they say otherwise. 300 Robux is `$3.00`. On [Android](../android.md#purchases), which is not built, the price is Google Play's own.
- A game sells through Google Play Billing on Android and nowhere else, and through no other provider there.
- A provider is a module of its own behind an interface, so that others are easily added.
- The products and passes a game sells are found in its places as [the ids of places](../packager.md#which-id-each-place-has) are, looked up on Roblox, and kept in a list the developer can change; that list is what the game reads.
- In a hosted game a purchase is never given on the client's word.
- A hosted game reaches PayPal by its REST Orders API, with a client id and a secret. Every call goes out from the game's own servers: nothing outside has to reach them.
- The single-player game sells through PayPal too, by a serverless [relay](purchase-relay.md) that the wizard deploys, on Cloudflare or one other host.
- The wizard asks for what the chosen outputs need, for a server, the single-player game or both, and leads the developer through setting up PayPal, the relay's host and the keys.

## Who does what

The game server here is the developer's for a hosted game. In the single-player game it is the one inside the game, and the provider is reached through the [relay](purchase-relay.md): the rest is the same.

```text
script: PromptProductPurchase
  -> game server: what it is, what it costs, whether it may be bought
  -> client: the prompt; the player presses Buy
  -> game server: writes the order in the game's data store
     game server -> provider: begin a payment; its name for the payment goes in the order
  -> client: opens the provider's page in the player's browser; the player agrees there
     game server -> provider: has the player agreed? then takes the money
  <- game server: marks the order paid; gives the pass, or asks ProcessReceipt
```

| Part | Where |
|---|---|
| Orders, money and the `Checkout` a game server takes payments with | `crates/roles/src/purchases/` |
| Providers, the list of what is sold, the `Till` and the `Cashier` at work on a thread of its own | `crates/payments` |
| The relay, its hosts and what deploys it | `crates/payments/relay`, `src/relay`, `src/hosts` |
| `MarketplaceService`, both sides, and what becomes of an order | `crates/script/src/market/` |
| The default prompt | `crates/client/src/shop.rs` |
| Finding ids | `crates/packager/src/purchases.rs` |
| Looking them up | `crates/download/src/sold.rs`, `open_cloud.rs` |
| The wizard's step | `crates/wizard/src/screens/purchases.rs`, `setup.rs`, `state/purchases.rs`, `setup.rs` |

## Orders

An order is one entry of the game's data store, in a store whose name is longer than a script may give one, so no script reads or writes it. It holds what is bought, its price in Robux, the amount asked, the place, the time, the provider's name for the payment, and its receipt once the money is taken. It is removed once what it is for is given.

- The amount is worked out by the server from the game's own list. The client sends only which prompt it answers, and where its player's browser is to go afterwards.
- **Nothing is lost by a server that stops.** The order is written before the payment begins, and the provider's name for the payment before the player is shown the page. A player's orders from before are read as they join, on whichever server, and each is asked after: one agreed to meanwhile is taken then, one taken already is found taken, and it is given once. An order with no payment's name was never shown to its player, and is dropped.
- **Money is taken once.** Taking it carries the same request id every time it is tried, so the provider answers a repeat with what became of the first. The order is marked paid over the version that was read, and only if the amount taken is at least the order's, in its currency.
- **The provider is asked in bounds**: after 3 seconds while the player waits at the prompt, and then after a twentieth of the time the order has been watched, 15 seconds at most; with nobody waiting, after 15 seconds to 10 minutes. No order is asked after twice at once.
- **A prompt waits 20 minutes** for its player to pay, then finishes as not bought and says so. What they pay for after that, or after closing the prompt, is still theirs. A payment that is declined ends the prompt and the order; one the provider holds back ends the prompt, and is given when it comes.
- A pass is given by an entry that says the user owns it. A product is given when `ProcessReceipt` returns `PurchaseGranted`; anything else leaves the order, and the function is asked again when the player joins again, buys something more, or a script sets it again, as on Roblox. A server that stops between the two asks twice, as Roblox may: a game tells by `PurchaseId`.
- A player may have 20 orders that are not paid. One not paid is dropped after 4 days, longer than PayPal keeps one.

Servers on many machines must share the data store, so each host needs the same `--data-url`; without it `agent` says that payments are off. The coordinator has no part in payments.

## A provider

`placewright_payments::Provider` is all anything else knows of one:

| Function | Gives |
|---|---|
| `name`, `title` | Its name in the project file, and as people know it |
| `fields` | What it needs of the developer: each a key, a label, an example, a help text, a check, what there is to choose from if it is a choice, which `Use` it is needed for, and whether it is secret |
| `guide` | How the developer gets those, a step each, with the page it is done on |
| `check(settings, asks)` | Whether it knows the developer by those, asked of the provider itself; a `Fault` if not, with a short name, the whole of it, and whether it is the service's own and may pass |
| `relay` | Its module of the [relay](purchase-relay.md#the-code), for the single-player game |
| `serves(use)` | Whether players can pay in a game played so, and if not why, as a sentence for the developer |
| `takes(currency)` | Whether it takes a currency |
| `open(settings, asks)` | A `Teller` at work. `asks` is how it reaches its servers: `Internet`, or a test's stand-in |

A `Use` is `Hosted` or `Alone`: on the developer's servers, or on the player's machine with a relay. The outputs of a project say which it has. The project file, the wizard, the packager and the server ask only these functions, and know no provider's fields.

A `Teller` has `begin(bill)`, which gives the page the player pays on and the provider's name for the payment, and `look(order, payment)`, which says how it stands and takes the money if the player has agreed.

**To add a provider:** write a module in `crates/payments/src` that implements `Provider`, and add it to the list in `providers()`. With more than one, the wizard shows a choice. One that serves `Alone` also gives its module of the relay. `fake.rs` is a second provider, for tests, which no project can name.

**Secrets.** A field marked secret is refused in the project file, which others may come to have. The wizard remembers it [where it keeps keys](../wizard.md#where-keys-are-kept); a build by the command line and a server take it from the environment, as `PLACEWRIGHT_PAYPAL_SECRET`. A build writes it to one file, the `payments.toml` of the folder that runs game servers, and to no pack, client, single-player game or browser file. The relay has it as a secret of its host.

## PayPal

It is reached by the [Orders API, version 2](https://developer.paypal.com/api/orders/v2/). The developer gives the mode, live or sandbox, and the client id and secret of an app made for it at developer.paypal.com. The game server, or the relay, asks for a token with the two, and keeps it until it runs out; creates an order (`POST /v2/checkout/orders`); has the player's browser open its `payer-action` page; reads the order until it is `APPROVED`; and captures it. A capture counts only if it is `COMPLETED`: the order says so of itself even when the money was declined.

- PayPal's [create call](https://developer.paypal.com/api/orders/v2/orders-create) gives a player 6 hours to open the page and 6 more to agree. One agreed to whose player does not come back in that time lapses, and is never charged.
- Once done, PayPal sends the browser to a page that says to go back to the game: the native client listens for it on a port of its own machine, and the browser client has `back.html`. Nothing is believed of it, and without it the purchase goes the same.
- PayPal recommends webhooks over asking again and again, and [says that it limits rates](https://developer.paypal.com/api/rate-limiting) without giving a number. A webhook would need a public address.
- **It has not been tried with PayPal**, live or in the sandbox: the tests stand in for its servers with the answers its documentation gives. Not verified: that it takes a return address of `http://127.0.0.1`, and what a player sees with no return address.
- A refund or a dispute takes nothing back from the player.

## What is sold

`[purchases]` in the [project file](../packager.md#the-project-file) holds the list: each product and pass with its id, name, description, price in Robux and icon. It goes to both packs beside [what is known of assets](../packager.md#what-is-known-of-an-asset), and `GetProductInfo`, the prompt and the price all read it. The provider's settings go to the server's `payments.toml` alone. What has no price is not for sale.

**Finding the ids.** The place's scripts are read by the same `Follower` that finds the ids of places, so an id is found through variables, tables, module constants, parameters and attributes. Products and passes are told apart by what takes them: the methods that prompt, `UserOwnsGamePassAsync`, `GetProductInfo` with its `InfoType`, and what `receipt.ProductId` is compared with or looks up in a table. After those, a number of a million or more that nothing uses in a way that can be followed counts if its names say it is one, as `Products = { Coins = ... }` or an attribute `VipPassId`. This looks only at places that use a purchase call at all, which is also what makes the wizard show its Purchases step. A use whose id cannot be told is listed for the developer to add by hand.

**Looking them up.** On the developer's click, with the keys and manners of [the asset step](../packager.md#downloading-assets), from Roblox's documented Open Cloud:

| For | Request | Scope |
|---|---|---|
| A product | `GET https://apis.roblox.com/developer-products/v2/universes/<experience>/developer-products/<id>/creator` | `developer-product:read` |
| A pass | `GET https://apis.roblox.com/game-passes/v1/universes/<experience>/game-passes/<id>/creator` | `game-pass:read` |

Both need the experience's id, which no place file holds and the developer types. An answer fills an entry nobody has touched, and marks it `fetched`; one changed by hand loses the mark and is not written over by a later scan or fetch, but for that row's own Fetch. One that fails says why and is left to fill in; it stops neither the wizard nor a build. These requests have been made only to a stand-in on the same machine, never with a real key.

## `MarketplaceService`

| Member | Here |
|---|---|
| `PromptProductPurchase`, `PromptGamePassPurchase` | From the server, or from a client for its own player. One prompt at a time: another meanwhile finishes as not bought |
| `PromptProductPurchaseFinished`, `PromptGamePassPurchaseFinished` | On both sides, with whether it was bought. A player who closes the prompt while paying is told of `false` and given what they pay for all the same |
| `ProcessReceipt` | With `PlayerId`, `PlaceIdWherePurchased`, `PurchaseId`, `ProductId`, `CurrencySpent` in Robux, `CurrencyType` and `ProductPurchaseChannel` |
| `UserOwnsGamePassAsync` | From either side, and not cached |
| `GetProductInfo`, `GetProductInfoAsync` of a product or a pass | From the list. `PriceInRobux` is the number in Robux, since scripts reckon with it |
| `PromptPurchase`, `PromptBundlePurchase`, `PlayerOwnsAsset`, `PlayerOwnsBundle` | Roblox's own goods: the prompt says it is not for sale, and nothing is owned |

The prompt is the panel `CoreGui.Purchase.Panel`, drawn by us: the item, its price in real money, Buy and Cancel. The client opens only an `https://` page, and only after its player pressed Buy; in a browser a page that is blocked opens from the panel's button.

A place played from its file charges nobody, as in Studio: the prompt says it is a test purchase, and gives it at once. Its names and prices are those of the project file beside it, if there is one. A game that was built and has no provider set, or a single-player game with no relay or told to sell nothing, says that nothing can be bought.

## Guests

A guest is a key on one computer, so what a guest bought is gone when the key is. The wizard warns when a hosted game that sells lets guests in. In the single-player game everything bought is in the save, however the player logs in, which the wizard's hover text for that game says.

## Not built

- [Restoring](purchase-relay.md#restoring-what-was-bought) what was bought in the single-player game on another machine or after a lost save.
- Subscriptions, Premium, bulk purchases and `BindReceiptHandler`, `GetDeveloperProductsAsync`, `GetPassOwnershipAsync`.
- Taking back what was refunded.
- The item's icon in the prompt. A game's own text that says `R$` is left as it is.

## Tests

None calls a provider or Roblox. `crates/payments` asks a stand-in for PayPal's servers (`stand_in.rs`) for tokens, orders and captures, with each way they fail; `crates/player/src/tests/purchases_place.rs` plays [the fixture place](../purchases-place.md) from both sides through the same stand-in: a purchase, a server that stops between the player's agreeing and the taking, one that stops after it, a decline, a player who never pays, a receipt put off, a pass, and a client that cheats; and the same place through a [stand-in for the relay](purchase-relay.md#tests). `crates/packager/tests/all/purchases.rs` finds ids, says what each choice of outputs needs, and builds every output to find the provider's secret in the game servers' folder and nowhere else, and the relay's private key and the host's token nowhere at all; `crates/download/tests/fetch.rs` looks ids up from a stand-in; `crates/wizard/tests/all/purchases.rs` drives the step and its stages, with a fetch and checks that hang while the window goes on.
