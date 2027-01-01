# Try a demo

Two games made with PlaceWright. Play them in your browser, or download them to see what your players would get.

| Game | In your browser | Multiplayer client | Single-player |
|---|---|---|---|
| **Car Driving** | [Play](https://car.placewright.dev/) | [Windows and Linux](https://github.com/PlaceWright/PlaceWright/releases/download/demos/Car-Driving-PlaceWright-Demo-client.zip) | [Windows](https://github.com/PlaceWright/PlaceWright/releases/download/demos/Car-Driving-PlaceWright-Demo-single-player-windows.zip) · [Linux](https://github.com/PlaceWright/PlaceWright/releases/download/demos/Car-Driving-PlaceWright-Demo-single-player-linux.zip) |
| **Baseplate** | [Play](https://baseplate.placewright.dev/) | [Windows and Linux](https://github.com/PlaceWright/PlaceWright/releases/download/demos/Baseplate-PlaceWright-Demo-client.zip) | [Windows](https://github.com/PlaceWright/PlaceWright/releases/download/demos/Baseplate-PlaceWright-Demo-single-player-windows.zip) · [Linux](https://github.com/PlaceWright/PlaceWright/releases/download/demos/Baseplate-PlaceWright-Demo-single-player-linux.zip) |

The browser and the client join the same server, so you can play together. Choose **Play as guest** to try one without an account.

- The browser needs WebGPU. Chrome has been tested; Firefox and Safari have not. If it is slow on a laptop, [the browser may be using the slower graphics card](hosting.md#when-it-runs-slowly-in-a-browser).
- To play a download, unzip it and open the `.exe`. On Linux, start the file ending in `-linux`. The builds are not signed yet, so if Windows says it protected your PC, choose **More info**, then **Run anyway**.
- An email account works for that one game. No email is ever sent, so a forgotten password cannot be reset: use one you use nowhere else.
- If a client says it is out of date, download it again: the demo servers have been updated.

**Car Driving** has a track on terrain, six cars and coins to collect: walk to a car, press E and drive with W, A, S and D. **Baseplate** is the empty place that Studio starts you with. Both place files are in the [repository](https://github.com/PlaceWright/PlaceWright/tree/main/fixtures/places), so you can build them yourself.

## Try the admin panel

[Open the admin panel's demo](https://placewright.dev/admin-demo/) to see how you would run a game of your own. The game in it is made up and is in your browser alone: kick players, stop servers and change settings as you like, and reload the page to start over. [More about the panel](admin-panel.md).

Ready to make your own? [Install PlaceWright](install.md).
