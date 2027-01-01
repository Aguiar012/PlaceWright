# Make a game from the command line

`placewright-cli` does what the wizard does, from a project file. Write `placewright.toml` beside your place file:

```toml
[game]
name = "My Game"

[[places]]
id = 1
file = "My Game.rbxl"
start = true

[outputs]
standalone = true        # the single-player game
client = true            # the client, for a hosted game
server = true            # the server files
coordinator = "https://play.example.com:50000"   # where players join; the client needs it
```

Then, in that folder:

```sh
placewright-cli check placewright.toml    # what the project and each place hold
placewright-cli build placewright.toml    # make the outputs, in build/ beside the file
placewright-cli help                      # every command and option
```

## The commands

| Command | Does |
|---|---|
| `check <placewright.toml or place>` | Reads the project and its places, or one place file, and says what they hold: scripts, each asset and where it stands, and what is missing |
| `build <placewright.toml>` | Makes the outputs the project asks for. `--out <folder>` writes them elsewhere; `--runtimes <folder>` takes the runtimes from elsewhere |
| `tree <place>` | Prints the place's instances. `--properties` adds their properties |
| `run <place>` | Starts the place's scripts with no window and steps them 60 times, or `--steps N`. `--script <file.luau>` runs a script of yours too |
| `serve <folder>` | Serves a folder over HTTP on this machine alone |

`build` ends with a line for each thing it `made` and each it `skipped`, with why.

Assets are downloaded in the [wizard](wizard.md) alone. The command uses the files already in the [assets folder](assets.md#where-the-files-are).

A game that sells things needs the payment provider's secret, which is never in the project file. `check` and `build` read it from the environment, as `PLACEWRIGHT_PAYPAL_SECRET` and, for a hosted game that sells through Google Play, `PLACEWRIGHT_GOOGLE_PLAY_SERVICE_ACCOUNT`: the whole text of the key file Google gives you.
