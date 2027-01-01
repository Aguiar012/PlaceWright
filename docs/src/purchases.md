# Selling things

What your game sells for Robux on Roblox, it can sell for real money here. Your scripts stay the same: `MarketplaceService`'s prompts, `ProcessReceipt`, `UserOwnsGamePassAsync` and `GetProductInfo` work for developer products and game passes. Players pay through PayPal, on PayPal's own page, and the money goes to your account.

> [!WARNING]
> **Payments have not been tried with PayPal's real service yet.** Test in PayPal's sandbox, then with a payment of your own, before any player pays.

A price is its price in Robux times what you say one Robux is worth: at the default, 0.01 USD, 300 Robux is $3.00.

## Setting up

If your scripts sell something, the wizard has a **Purchases** step. It lists the products and passes it found, and leads you through each service:

1. **PayPal.** Make an app at [developer.paypal.com](https://developer.paypal.com), and paste its client id and secret.
2. **Names and prices from Roblox.** Fetch them with an API key that has `developer-product:read` and `game-pass:read`, or type them.
3. **A relay, for the single-player game only.** With no server of yours to hold the secret, a small program on Cloudflare or Deno Deploy takes the payments. The wizard deploys it to your own account there.

An item with no price is not for sale. If the single-player game should sell nothing, say so in the same step.

## Good to know

- A hosted game's server gives what was bought only after PayPal says that it was paid, never on the client's word.
- What was bought in the **single-player game** is in the player's save alone. A lost save loses it.
- A **guest** who loses their key loses what they bought. Offer another [way to log in](login.md) in a game that sells.
- A hosted game's [admin panel](admin-panel.md) lists what was sold, and what was paid for and not yet given.
- A refund in PayPal takes nothing back in the game.
- Subscriptions, Premium and Roblox's own catalogue items are not sold.
- On [several machines](hosting.md#several-machines), payments need a shared database, `data-url`.
- You are the seller. Tax, refunds and consumer law are yours to see to.

The secret is kept in Windows' Credential Manager and in the server's `payments.toml`, and nowhere else. Keep that file as private as the game key.
