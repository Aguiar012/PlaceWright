# Images, sounds and other assets

A place file does not hold your images, sounds and meshes. It names them by id, as `rbxassetid://123456`. A built game fetches nothing by id as it runs, so each one must be a file in your project before you build.

PlaceWright finds those ids in your places' properties and in your scripts, including ids a script joins together. The wizard's **Assets** step lists them all.

## Download your own

1. In Roblox's [Creator Dashboard](https://create.roblox.com/dashboard/credentials), make an API key with the permission `legacy-asset:manage`. Add `asset:read` too, and the wizard can tell you whose an asset is when it is refused.
2. In the wizard's Assets step, paste the key and press **Download**.

The key reaches what its account can use, in that account's groups too. You can add several keys. An asset that belongs to someone else, or to Roblox, is refused: supply a file of your own for it. Use only assets that you have the right to use outside Roblox.

Downloads are kept in `%LOCALAPPDATA%\PlaceWright\assets` for all your projects, so nothing is fetched twice.

## Where the files are

The files are in `assets` beside your project file. Each is named for its id, such as `123456.png` or `123456.ogg`, so you can also put them there by hand.

| Kind | Files used |
|---|---|
| Images | PNG, JPEG, BMP, TGA, GIF and WebP |
| Sounds | WAV, Ogg Vorbis, MP3 and FLAC |
| Meshes | Roblox mesh files, as downloaded. FBX and glTF are not |
| Models, animations, unions, clothing | `.rbxm` and `.rbxmx` |
| Fonts | Font files |
| Videos | WebM with VP8 and Vorbis. Others are converted, if you have [`ffmpeg`](https://ffmpeg.org) |

What Roblox ships with its own programs, such as the default sky, the character and its sounds, is replaced by PlaceWright's own originals.

## An id that was missed, or is none

A script can make an id in a way that cannot be followed. Add such ids by hand in the Assets step, or as `extra-ids` in the [project file](project-file.md#assets). A number wrongly taken as an asset can be unticked, or listed in `skipped-ids`.
