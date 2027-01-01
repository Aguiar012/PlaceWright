# Google Play's billing

How a game sells through Google Play on Android: the provider `google-play` in `crates/payments/src/google_play`. What becomes of an order is in [purchases](purchases.md), and what a [store of the device](purchases.md#a-store-of-the-device) is.

**No game can choose it yet.** The server's half, the single-player game's check and the sending of the list are built; [the app's half](#the-apps-half) is not, and a game that chose it would promise its players a shop that is not there. So it is in `planned()` and not in `providers()`, and a project file that names it is told so. Moving it from the one to the other is all that lets games choose it, in the wizard too, whose [side](../wizard.md#setting-up) is built.

**No purchase has been tried with Google.** Google has given a real service account an access token, answered a list of products that is empty with 204 and no body, and refused an account without the permission with 401 `permissionDenied`. Everything else here is from Google's public documentation, and the tests ask a stand-in made from that.

**Proposed:** everything in this doc.

## What the developer gives

| Field | For | Where it goes |
|---|---|---|
| `app-id` | Both | The project file; the server's `payments.toml`; the single-player game's pack. Several have commas between them, for a game whose client and single-player game are two apps |
| `service-account` | A hosted game, and sending the list | **Secret**: the whole text of the JSON file Google gives for a service account's key. `payments.toml`, or the environment as `PLACEWRIGHT_GOOGLE_PLAY_SERVICE_ACCOUNT`; never the project file, a pack, a client or a log |
| `licence-key` | The single-player game | The project file and the single-player game's pack. It is public: the half of a key that [Play Console shows](https://support.google.com/googleplay/android-developer/answer/186113) under Licensing on the app's Monetization setup page |

In `payments.toml` the JSON is one TOML text in `'...'`. On a command line it is the file's text in the variable: `PLACEWRIGHT_GOOGLE_PLAY_SERVICE_ACCOUNT="$(cat key.json)"`, or `$env:PLACEWRIGHT_GOOGLE_PLAY_SERVICE_ACCOUNT = Get-Content -Raw key.json`. In the wizard the developer chooses the file, and it keeps the four fields that are used (`service::Account::short`), on one line. It is the text and not the file's path, so that it goes the way of PayPal's secret everywhere. What is wrong with it is said without repeating any of it.

`check` asks for a token with the key, and for the list of [voided purchases](https://developers.google.com/android-publisher/voided-purchases) of each app, which needs no purchase to ask by. It tells apart a key Google does not take, an API that is not turned on, an account that is not let in, an app that is not there, too many questions, and Google being out of order. It cannot tell whether the account may consume: that shows at the first purchase. Nor can anyone be asked whether a licence key is the app's.

## A hosted game

The server signs a word with the service account's key, RS256 by `ring`, and [exchanges it for an access token](https://developers.google.com/identity/protocols/oauth2/service-account), kept until a minute before it runs out and asked for anew if Google takes it no longer. Then, for a token the player's device handed in:

1. `GET` [`purchases/productsv2/tokens/<token>`](https://developers.google.com/android-publisher/api-ref/rest/v3/purchases.productsv2), of each of the apps in turn.
2. Compare: the product, `obfuscatedExternalAccountId` and `obfuscatedExternalProfileId` must all be this order's.
3. `POST` [`purchases/products/<product>/tokens/<token>:consume`](https://developers.google.com/android-publisher/api-ref/rest/v3/purchases.products/consume), unless it was consumed before. That acknowledges it too.

| Google says | The order |
|---|---|
| No such purchase; one of another product, account or order | `NotIts`: refused, and waits for its own |
| `PENDING` | `Coming`: kept, however long it takes |
| `CANCELLED`; more than one bought at once | `Over`: dropped |
| `PURCHASED`, and consumed now or before | `Paid` |
| Anything else, a fault or no answer | `Unknown`: asked again later |

One consumed before is paid as well, since its tags say that it was for this order. So a server that stops at any point leaves an order the next one goes on with, and it is given once: [the order](purchases.md#orders) is removed as it is given.

- **The tags** go with a purchase as its [obfuscated ids](https://developer.android.com/reference/com/android/billingclient/api/BillingFlowParams.Builder), of 64 characters at most, in which Google blocks anything that tells who a player is. The account is 32 characters of a hash of the game's id and the user's; the order is its own random id.
- **Test purchases** have a `testPurchaseContext`. The server's log says of each that nobody paid real money; they give the same as others.

## A game played alone

There is no relay. Google [signs each purchase](https://developer.android.com/reference/com/android/billingclient/api/Purchase) with a key it keeps for the app, and the game checks that with the public half in its pack (RSA, PKCS #1 v1.5 with SHA-1). The signed text must also name the app, the product, the account, the order and the token that was handed in. What a server would ask Google to do is then the app's to do:

```text
device -> game: a purchase, signed
game: checks it, and that it is this order's -> device: finish it
device: consumeAsync -> Google
device -> game: it is finished
game: checks it again, marks the order paid, gives it
```

It is consumed before it is given. A game that stops anywhere before the last line finds the order with its purchase the next time and has it finished again, which the device says yes to for one consumed already. The other way round, one that stopped after giving would leave a purchase that could not be bought again.

**What this protects from:** a purchase made up, altered, of another app, another player's, or used before, in a game nobody changed. That is what the common tools for free purchases do: they answer in Google Play's place, and cannot sign.

**What it does not:** anyone who changes the game on their own phone, its public key or its save, can give themselves anything, as in any game with no server. A purchase paid and then refunded stays given. The game also takes the device's word that it was consumed: a phone that lies about it has still paid once for each thing given. Google [advises checking on a server](https://developer.android.com/google/play/billing/security) for these reasons, and a hosted game does.

A payment that is paid later and is not within 30 days is dropped, as nobody tells the game that it will never come.

## What was chosen, and why

- **A pass is consumed like a product.** Google leaves it to the developer whether a product is used up. Here what a player owns is the game's own record of the user, which is what makes a pass bought on a phone theirs on a computer. A purchase that is only acknowledged stays with the Google account: a second user of the game on that phone could never buy the pass, nor could a player who started again. The price of it is that Google cannot be asked later what was owned, so the single-player game cannot [restore](purchase-relay.md#restoring-what-was-bought) a pass from it.
- **A purchase with no order's tag is neither given nor finished.** It was made outside the game: with a promo code, from a featured product in the store, or as a reward, which [have no obfuscated ids](https://developer.android.com/google/play/billing/test/out-of-app). No user of the game is known for it. Google [gives the money back after 3 days](https://developer.android.com/google/play/billing/integrate) if nobody acknowledges a purchase, and until then the product cannot be bought again on that account. The client's log says so, and the guide tells the developer to make no promo codes and feature no products. Google offers `orders.refund` to do it at once; the game does not, as nothing else here gives money back by itself.
- **An order with no token is dropped after 4 days**, as any that is not paid. A purchase for it that is handed in after that has no order left, so nobody finishes it and Google refunds it, if it has not by then.
- **Several bought at once are refused**, as a game is told of one. The products the wizard makes do not allow it.
- **Refunds take nothing back**, here or with PayPal: a provider tells nothing of them.

## The products in Google Play

Each product and pass has to be in Google Play before it can be sold. Its id is `product_<id>` or `pass_<id>`, by Play's rules: small letters, digits, `_` and `.`, a letter or digit first; an id can never be changed or used again.

`google_play::catalog::send(settings, sales, language, prices, job)` puts the list there by [`monetization.onetimeproducts`](https://developers.google.com/android-publisher/api-ref/rest/v3/monetization.onetimeproducts), for each app. It takes the same `Job` as a relay's deployment: it says what it is doing and how far it is, and stops between two requests when told to. Sent again, it goes on where it was.

- **New ones** are made with the name, the description and a price for every country, which [Google works out](https://developers.google.com/android-publisher/api-ref/rest/v3/monetization/convertRegionPrices) from the project's price, and are turned on. That price is taken as before tax; Google adds the tax where prices have it in them.
- **Those there** get the project's name and description if they differ, in the one language; other languages stay. **Their prices stay** with `Prices::Keep`, whatever the project says. Only `Prices::Reset`, for a developer who asks, sets them anew, in the countries they are sold in.
- One the developer turned off stays off; one made in Play Console with another purchase option is sold as it is there; one not on the list is left alone.
- A name is cut to 55 characters and a description to 200; one with no description has its name there.
- `Sent` lists what was made, changed, the same, off, and refused with why. One refused does not stop the rest.

**What the API cannot do**, and the developer does in Play Console: make the app; upload its first bundle, with the billing library in it, which must be [on a track before products can be made](https://developer.android.com/google/play/billing/getting-ready); set up the payments profile; name licence testers; show the licence key; give a product its icon.

## The app's half

What the Android player is still to have: a `DeviceStore` over the Google Play Billing Library, version 9.2.1 (`com.android.billingclient:billing:9.2.1`, [release notes](https://developer.android.com/google/play/billing/release-notes)), given to the client with `Client::set_device_store`. No call of `DeviceStore` waits: each posts to the app, and the answers are kept until `poll`. The library's calls are in [its guide](https://developer.android.com/google/play/billing/integrate).

| When | The app |
|---|---|
| It starts | `BillingClient.newBuilder(context).setListener(listener).enablePendingPurchases(PendingPurchasesParams.newBuilder().enableOneTimeProducts().build()).enableAutoServiceReconnection().build()`, then `startConnection`. What is asked before `onBillingSetupFinished` says `OK` waits for it; if it says otherwise, a price is answered with `None` and a sale with `Failed` |
| `price(product)` | `queryProductDetailsAsync` with a `Product` of that id and `ProductType.INAPP`. Found: keep the `ProductDetails`, and answer `Price` with `getFormattedPrice()` of the offer to sell, from `getOneTimePurchaseOfferDetailsList()`. In `getUnfetchedProductList()`, or a fault: `None` |
| `buy(sale)` | On the main thread, `launchBillingFlow(activity, params)`: `setProductDetailsParamsList` with the kept `ProductDetails` and the same offer's `getOfferToken()`, `setObfuscatedAccountId(sale.account)`, `setObfuscatedProfileId(sale.order)`. Remember `sale.order` as the sale that is open. A result other than `OK` is answered as below |
| `onPurchasesUpdated`, `OK` | For each purchase, `Purchase`. This also comes for a pending one that is now paid, and then no sale may be open |
| ... `USER_CANCELED` | `Closed` with the open sale's order |
| ... `ITEM_ALREADY_OWNED` | `Failed`, and then as `unfinished()`: an earlier purchase has still to be finished |
| ... anything else | `Failed` with the open sale's order, and the code and `getDebugMessage()` as why |
| `unfinished()`, and each `onResume` | `queryPurchasesAsync` with `ProductType.INAPP`; for each, pending ones too, `Purchase`. The one in `onResume` is not asked for by the client, and is what brings a payment made while the game was in the background |
| `finish(order, token)` | `consumeAsync` with `ConsumeParams` of the token, which is all before the first comma of what it is given. `OK` or `ITEM_NOT_OWNED`: `Finished` with the order. Anything else: say nothing, and the game asks again |

- A **`Purchase`** has `order`: `getAccountIdentifiers().getObfuscatedProfileId()`, or empty if there is none; and `token`: `google_play::handed(getPurchaseToken(), getOriginalJson(), getSignature())`, the three as they are, in a hosted game too. The JSON must not be parsed and written again: the signature is of its bytes.
- The app itself never acknowledges or consumes but in `finish`, which only a game played alone calls.
- It logs no token, JSON or signature.
- A device with no Google Play has no `DeviceStore`, or one whose prices are all `None`.

## Trying it

1. In Play Console: the [payments profile](https://support.google.com/googleplay/android-developer/answer/3092739), and the app.
2. Upload a bundle with the billing library in it to the internal testing track, and take part in the test on the phone.
3. Under Settings, License testing, add the phone's Google account. A [licence tester](https://developer.android.com/google/play/billing/test) pays with test cards, one of which is pending for some minutes, and may use a copy that was installed directly. Nobody else can buy in such a copy.
4. In Google Cloud: a project, the [Google Play Android Developer API](https://console.developers.google.com/apis/api/androidpublisher.googleapis.com/) turned on, a service account, and a JSON key of it, kept outside the repo.
5. In Play Console, Users and permissions: [invite the service account's email](https://developers.google.com/android-publisher/getting_started) with "View financial data" (for the whole account it is called "View financial data, orders, and cancellation survey responses"), "Manage orders and subscriptions" and "Manage store presence".
6. The licence key from Monetization setup.
7. Run the check, send the list, then buy.

For a licence tester a purchase nobody acknowledges is refunded after 3 minutes and not 3 days.

**To find out with Google**, as its documentation does not say:

- The names in the signed JSON: `packageName`, `productId`, `purchaseToken`, `purchaseState`, `obfuscatedAccountId`, `obfuscatedProfileId`, `quantity` and `orderId` are known from public examples, and that `purchaseState` is 0 for a paid one. Any state but 0 and 1 is taken for pending.
- That the signature is made with SHA-1, as in Google's samples; the reference says only PKCS #1 v1.5.
- The status and the words with which it refuses. Whatever is not known is `Unknown`, and loses nothing.
- Whether it takes the tax-free price as meant, and the region version as it gives it.

## Tests

`google_play/stand_in.rs` plays Google's servers, which check the signed word, and Google Play on each device. `google_play/tests.rs` has every answer and fault, a stop between each two steps, purchases of another order, player, product and app, signatures forged and altered, and the list sent, stopped, sent again and refused. `crates/player/src/tests/purchases_google_play.rs` plays [the fixture place](../purchases-place.md) on a phone both hosted and alone. Each test makes its own keys (`placewright_testkit::keys`).
