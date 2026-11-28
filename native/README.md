# native/

The tool loads Steam's client library to talk P2P. It looks for, in order:

1. `native/steam_api64.dll` (next to the tool)
2. `steam_api64.dll` (next to the tool)
3. `Bin64/steam_api64.dll` (the one the game ships with)

Option 3 always exists if you run the tool from inside the game folder, so nothing here
is strictly required.

## Why you want a copy here

This folder is **deliberately empty in the repository**. The modern
`steam_api64.dll` is Valve's redistributable and is not ours to publish.

The game's own 2013 build works for short runs, but it faults when polled repeatedly in
a long-lived process, which makes it unreliable for a host that stays up for a whole
session. If you want the stable path, copy Valve's current redistributable here from the
Steamworks SDK (`redistributable_bin/win64/steam_api64.dll`).

`ggxnet.exe steamid` reports which backend it loaded:

* `flat (modern SDK)` — the modern entry points, callbacks are safe
* `vtable (2013 SDK)` — the legacy path, works but not for long sessions
