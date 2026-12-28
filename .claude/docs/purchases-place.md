# The purchases place

`fixtures/places/18-purchases/Purchases.rbxlx` is a small ground with a list of buttons at the side of the screen, one for each thing the game sells. Its project file, `placewright.toml` beside it, holds the list of what is sold, with made-up ids and an email address that is nobody's.

```
placewright-player fixtures/places/18-purchases/Purchases.rbxlx
```

Played from its file, its names and prices are those of the project file beside it, and nobody is charged: the prompt says so and gives at once. To see the wizard's section, open `placewright.toml` in it.

| Button | Sells | What it should do |
|---|---|---|
| `BuyCoins` | Product 1810000001, 300 Robux | Asks `$3.00`; `ProcessReceipt` gives 100 coins |
| `BuyChest` | Product 1810000002, 150 Robux | Asks `$1.50`. `ProcessReceipt` puts the first receipt off, and gives 25 coins when asked again: on joining again or at the next purchase |
| `BuyRetired` | Product 1810000003, no price | Says it is not for sale |
| `BuyGold` | Pass 1820000001, 499 Robux | Asks `$4.99`; owned from then on, and then says so |
| `BuyVip` | Pass 1820000002, 1250 Robux | The same at `$12.50` |
| `Cost` | | Shows what `GetProductInfo` says of the coins and of Gold |

The labels `Coins`, `Chest` and `Passes` show what the player has, and `Info` what was asked.

No id is written where it is used: the products are in a table of the module `ReplicatedStorage.Shop`, Gold's in a variable there, and VIP's in the module's attribute `Vip`. The scripts are `StarterPlayerScripts.Panel`, which prompts, and `ServerScriptService.Receipts`, which gives.

`crates/player/src/tests/purchases_place.rs` presses the buttons and stands in for the provider, and `crates/packager/tests/all/purchases.rs` finds the five ids. [The design](design/purchases.md) says how purchases work.
