# Purchases

What a game sells for Robux on Roblox it sells for real money here, through `MarketplaceService` and a payment provider of the developer's choice. PayPal is the one there is.

**Proposed:** everything in this doc but these, which are decided:

- Prices are shown as real money and never as Robux or a currency of the game's: a price in Robux times what the developer says one Robux is worth, 0.01 in USD unless they say otherwise. 300 Robux is `$3.00`.
- A provider is a module of its own behind an interface, so that others are easily added.
- The products and passes a game sells are found in its places as [the ids of places](../packager.md#which-id-each-place-has) are, looked up on Roblox, and kept in a list the developer can change; that list is what the game reads.
- A purchase is never given on the client's word.

## Who does what

```text
script: PromptProductPurchase
  -> game server: what it is, what it costs, whether it may be bought
  -> client: the prompt; the player presses Buy
  -> game server: writes the order in the game's data store, then has the provider begin
  -> client: opens the provider's page in the player's browser; the player pays there
     provider -> coordinator: POST /v1/payments/<provider>
     coordinator -> provider: is this yours? then marks the order paid
  <- game server: sees the order paid; gives the pass, or asks ProcessReceipt
```

| Part | Where |
|---|---|
| Orders, money and the `Checkout` a game server begins payments with | `crates/roles/src/purchases/` |
| Providers, the list of what is sold, `settle`, the `Till` | `crates/payments` |
| `MarketplaceService`, both sides | `crates/script/src/market/` |
| The default prompt | `crates/client/src/shop.rs` |
| The route providers reach | `crates/server/src/coordinator/payments.rs` |
| Finding ids | `crates/packager/src/purchases.rs` |
| Looking them up | `crates/download/src/sold.rs`, `open_cloud.rs` |
| The wizard's section | `crates/wizard/src/screens/purchases.rs`, `state/purchases.rs` |

## Orders

An order is one entry of the game's data store, in a store whose name is longer than a script may give one, so no script reads or writes it. It holds what is bought, its price in Robux, the amount asked, the place, the time, and the provider's name for the payment once it came. It is written before the payment begins, and removed once what it is for is given, so nothing that was paid for is lost by a server or a coordinator that stops in between.

- The amount is worked out by the server from the game's own list. The client sends only which prompt it answers.
- An order is marked paid by `settle` alone, on the coordinator, when the provider has confirmed the notification and the amount is at least the order's, in its currency. The write is made only over the version that was read.
- The game server looks at the order every 2 seconds while its player waits at the prompt, and every 20 otherwise. A player's orders from before are read as they join, on whichever server.
- A pass is given by an entry that says the user owns it. A product is given when `ProcessReceipt` returns `PurchaseGranted`; anything else leaves the order, and the function is asked again when the player joins again, buys something more, or a script sets it again, as on Roblox. A server that stops between the two asks twice, as Roblox may: a game tells by `PurchaseId`.
- A player may have 20 orders that are not paid. One not paid is dropped after 30 days.

The coordinator and the game servers must share the data store. `run` on one machine has them share the save folder; with many machines each needs the same `--data-url`, and without it `coordinator` and `agent` say that payments are off.

## A provider

`placewright_payments::Provider` is all anything else knows of one:

| Function | Gives |
|---|---|
| `name`, `title` | Its name in the project file, and as people know it |
| `fields` | What it needs of the developer: each a key, a label, an example, a help text and a check. The project file checks them and the wizard draws them, neither knowing what they are |
| `takes(currency)` | Whether it takes a currency |
| `begin(settings, bill, notify)` | The page the player pays on, or that nothing is to be paid |
| `names(body)` | The order a notification says it is about, before anything is believed. One that names no unpaid order is dropped there, and the provider not asked |
| `confirm(settings, body, asks)` | Whether the notification is the provider's own and to this developer, and what was paid. `asks` is how it reaches its servers, and a test's stand-in |

**To add a provider:** write a module in `crates/payments/src` that implements `Provider`, and add it to the list in `providers()`. The project file, the wizard, the outputs, the coordinator's route and the game server need no change; with more than one, the wizard shows a choice. `fake.rs` is a second one, for tests, which no project can name.

## PayPal

It needs the email address of a PayPal account and nothing else, no key and no secret. The player pays on the page of a payment button (`_xclick`), whose address carries the order, and PayPal posts an [Instant Payment Notification](https://developer.paypal.com/api/nvp-soap/ipn/IPNImplementation) to the coordinator, which sends it back to PayPal to be told `VERIFIED` or `INVALID`. It counts only if verified, `Completed`, and paid to the developer's address.

- **PayPal has deprecated this button** (Payments Standard) and [says not to use it for new integrations](https://developer.paypal.com/docs/archive/paypal-payments-standard/integration-guide/html-reference-landing/). It is what works with an email address alone. What PayPal recommends instead needs an account's API credentials, and would be another provider, or more fields of this one.
- **No real payment has been made with it.** The tests stand in for PayPal's servers with the answers its documentation gives.
- A player can change the amount in the page's address; a payment of less than the order is not taken for paid, and the developer has to refund it.
- A refund or a dispute takes nothing back from the player.
- PayPal has to reach the coordinator: at a public address, with a certificate of a public authority. The game key's own certificate will not do, and the server warns. Two more things are not verified: whether PayPal sends notifications to a port other than 443 or 80, and whether it speaks TLS 1.3, the only version the coordinator does. A proxy on port 443 with `--plain-http` behind it avoids both.

## What is sold

`[purchases]` in the [project file](../packager.md#the-project-file) holds the list: each product and pass with its id, name, description, price in Robux and icon. It goes to both packs beside [what is known of assets](../packager.md#what-is-known-of-an-asset), and `GetProductInfo`, the prompt and the price all read it. The provider's settings go to the server's `payments.toml` alone. What has no price is not for sale.

**Finding the ids.** The place's scripts are read by the same `Follower` that finds the ids of places, so an id is found through variables, tables, module constants, parameters and attributes. Products and passes are told apart by what takes them: the methods that prompt, `UserOwnsGamePassAsync`, `GetProductInfo` with its `InfoType`, and what `receipt.ProductId` is compared with or looks up in a table. After those, a number of a million or more that nothing uses in a way that can be followed counts if its names say it is one, as `Products = { Coins = ... }` or an attribute `VipPassId`. This looks only at places that use a purchase call at all, which is also what makes the wizard show its section. A use whose id cannot be told is listed for the developer to add by hand.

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

A place played from its file charges nobody, as in Studio: the prompt says it is a test purchase, and gives it at once. Its names and prices are those of the project file beside it, if there is one. A game that was built and has no provider set says that nothing can be bought.

## Guests

A guest is a key on one computer, so what a guest bought is gone when the key is. The wizard warns when a game that sells lets guests in.

## Not built

- Purchases in the single-player game, which has no server a provider could tell of a payment.
- Subscriptions, Premium, bulk purchases and `BindReceiptHandler`, `GetDeveloperProductsAsync`, `GetPassOwnershipAsync`.
- Taking back what was refunded.
- The item's icon in the prompt. A game's own text that says `R$` is left as it is.

## Tests

None calls a provider or Roblox. `crates/payments` has PayPal's page and each answer to its notification; `crates/server/tests/payments.rs` posts to the coordinator's route over HTTP; `crates/player/src/tests/purchases_place.rs` plays [the fixture place](../purchases-place.md) from both sides with the fake provider, a client that cheats among them; `crates/packager/tests/all/purchases.rs` finds ids; `crates/download/tests/fetch.rs` looks them up from a stand-in; `crates/wizard/tests/all/purchases.rs` drives the section, with a fetch that hangs while the window goes on.
