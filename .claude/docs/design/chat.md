# Chat

Part of the [headless core design](../core-design.md): `placewright-chat`, from what a player types to what every player sees. It knows no script and no socket. A callback a script gave is a closure in `Hooks`, called with nothing borrowed. `crates/script/src/chat` is the binding, and `legacy.rs` in it the older `Chat` service. Members are listed in [the feature's file](../features/chat.md).

| File | Holds |
|---|---|
| `lib.rs` | What a host or a binding calls: `send`, `Hooks`, `Switches`, `set_filter`, `set_clock`, `set_emote`, `take_done` |
| `server.rs` | Channels, seats, the flood limit, the filter and delivery |
| `client.rs` | Sending, what arrives, and what the default commands do |
| `commands.rs` | The default commands, and which command a text is |
| `shown.rs` | The `TextChatMessage` and how callbacks and properties change it |
| `window.rs`, `pane.rs` | The window, tabs, bar, suggestions and button |
| `bubbles.rs` | The bubbles |

## A message's way

1. The client makes a `TextChatMessage` whose `Status` is `Sending`, runs its own `OnIncomingMessage` on it, shows it, and says a [word](client-and-server.md#words) to the server. A command goes the same way, and is triggered on the client at once.
2. The server looks whether the sender has a `TextSource` in the channel that `CanSend`, whether the text and metadata have 200 characters at most, and how many messages came lately. It answers a refused one with its `Status`.
3. It asks the filter once, for everyone, or for the one other reader of a channel of two. A filter may answer later; one sender's messages keep their order.
4. For each player in the channel it asks `ShouldDeliverCallback`, and says the message to those it may go to. The sender's copy takes the place of the first by its id.
5. Each client runs `TextChannel.OnIncomingMessage` or the service's, merges the properties they give, fires `MessageReceived`, and draws the line and the bubble.

What [whoever hosts the game](admin-panel.md#asking-a-game-server) announces goes from the server to every client as a word of its own (`announce` in `lib.rs`), with no filter, and each client shows it as a line of the system's in `RBXSystem` or else `RBXGeneral`. A client whose chat cannot show it hands it to the runtime, as `take_announced`, for a notification.

A mute is the player's own: their client shows nothing of who is muted. A message stays in the tree's keeping until `take_done` tells its host that the chat is done with it; the runtime then frees it once no script holds it. `SendAsync` waits, and looks at the start of each step whether `Status` is still `Sending`.

## What is drawn

The window is instances in the client's `CoreGui`, laid out and drawn as [the interface](gui.md) is, in the native player and the browser alike. It is at most 0.4 of the screen wide and 0.3 high, and 475 by 275 pixels, times the configuration's scales. The key of `KeyboardKeyCode` opens it and puts the player in the bar. Tabs show with `ChannelTabsConfiguration.Enabled`; without them one window holds every channel. On a touch screen whose shorter side is 500 pixels or less it starts closed.

What nobody minds goes, until nothing of the window is left on the screen:

- The ground, the bar and the bar's hint go 3.5 seconds after the window was opened, or the pointer left it, or the player stopped typing. A new message does not bring them back.
- The words go 30 seconds after that or after the last message, and a new message brings them back.
- The pointer over the window, typing, and opening it bring back all of it. Opening shows it at once; else it comes and goes over about 0.6 seconds, quickest at first.

### The older chat

A place whose `ChatVersion` is `LegacyChatService`, or whose file names none, as one built by a tool such as Rojo, gets this same chat in the older one's dress, with the times above:

- It starts closed on every screen. The button in the top bar opens it, as does `SetCore("ChatActive")`. The words that greet the player are not counted as unread.
- With its bar it takes 0.4 by 0.34 of the screen under the top bar, from the left edge, whatever the configurations say of place, size and look. The bar is the lowest 42 pixels, with 2 between it and the messages, which begin at the top.
- Its grounds are black at a transparency of 0.6 with square corners, its words `SourceSansBold` at 18, and what is typed is black in a white box at 0.6.

Studio shows the open window for a moment as a playtest starts, before its core interface closes it; here it is never seen.

A bubble stands 1.5 studs over the head, 300 pixels wide at most, over the last, and goes after `BubbleDuration`. Past `MinimizeDistance` a stack is one bubble with dots.

**Proposed:** the newer window's size and place, that it fades as the older one was seen to, and the bubbles' numbers; `/` opening the older chat while it is closed; a flood limit of 7 messages in 15 seconds; 200 characters; colours of names by the player's id, from a palette of our own, or by team; text shown as it was typed, with no rich text, unless a callback gives some; whispers headed "To" and "From"; Backspace in an empty bar, or `/t` again, goes back to everyone; the words that greet a player; this chat, with its commands and channels, for a place that asks for the older one; a message that no script may write to; the words of the errors; and one chat group for everyone.

## A game without a chat

With [`options.chat`](../packager.md#the-project-file) false, or `chat = false` in the [`server.toml`](server-executable.md#the-config-file) of a hosted game, which stands in its place, the game has no chat to see: no window, bar, suggestions, bubbles or button in the top bar, and no key opens one. What follows in the bar begins where the button would be. `Runtime::leave_out_chat` says so, through `Client::set_options`, before any script runs, and sets `Switches::left_out`; the client's `CoreGui` then holds nothing of the chat. No script brings it back: `SetCoreGuiEnabled` and `SetCore("ChatActive")` are taken and change nothing, and `GetCoreGuiEnabled` and `GetCore("ChatActive")` give false.

**Proposed:** what `TextChatService` does then. Channels, their sources and the commands are there, `SendAsync` still sends, the filter and `ShouldDeliverCallback` are still asked, and `OnIncomingMessage`, `MessageReceived` and `Chatted` still tell scripts, so a game can have a chat of its own. `DisplayBubble` does nothing, `BubbleDisplayed`, `OnBubbleAdded` and `OnChatWindowAdded` are not called, a place's own `TextChannelWindow` stays empty and its `ChatInputBarConfiguration.TextBox` sends nothing by itself, and nobody is greeted.

## Not built

- Suggestions of emoji, translation, and the settings of parents and ages, which are the platform's.
