# GGXNet

Steam P2P transport plus a settings panel for **GasGuzzlers Extreme**, so a session
no longer needs a port-forwarded dedicated server and a master server that has been
dead for years.

How this was worked out, with the evidence for each claim, is in
[ARCHITECTURE.md](ARCHITECTURE.md).

## What it does

* **No port forwarding.** The game's UDP traffic is carried over Steam P2P, including
  Valve's relay network for pairs behind symmetric NAT.
* **A UI for server-only rules.** Laps, mode, win conditions, bots, votes, rubber
  banding, admin list and the rest of the `Network` VarSet, with typed controls and
  descriptions instead of hand-editing XML.
* **One-click hosting.** The panel writes the config, starts `GGDedicatedServer.exe`
  and starts the tunnel.

Nothing in the game install is modified. The only write is
`Bin64/GGDedicatedServer.xml`, and the first save leaves a `.xml.orig` backup.

## Requirements

* Windows x64, Steam running and signed in, owning app id **243800**.
* The game installed. The tool does **not** have to live inside the game folder:
  run `ggxnet root "C:\path\to\GasGuzzlersExtreme"` once and it is remembered next to
  the exe. `Start Panel.cmd` asks for the path on first run.
* Rust only if you want to rebuild. A prebuilt `ggxnet.exe` is included.

## Hosting

1. Run `Start Panel.cmd`. The settings page opens at `http://127.0.0.1:8099/`.
2. Put your friends' SteamID64s in **Players allowed in** (comma separated).
3. Set your rules, then press **Start dedicated server**, then **Start tunnel**.
4. Start the game: **Multiplayer -> CONNECT TO IP -> `127.0.0.1`**.

## Joining

Run `ggxnet agent` once and leave it resident:

```
ggxnet agent                 # binds 127.0.0.1:3555 and waits
```

It sits idle until the game actually asks for a host, then resolves whoever is hosting
from the Steam friend list and bridges the session. Nothing is configured in advance,
so the player just clicks **Join Game** next to your name in Steam — the game publishes
its own lobby, so that path exists without any help from us. **CONNECT TO IP ->
`127.0.0.1`** works identically as a fallback.

`Join.cmd` still exists for a one-off join without the resident agent, and
`ggxnet join --peer <steamid64>` for a public session where you are not Steam friends.

```
ggxnet.exe join --peer 76561198439830025 --root ..
```

The join tunnel listens on `127.0.0.1:3555`, the port the game expects, so the only
address you ever type is the loopback one.

### Packaging a kit for someone else

`pack-joiner.cmd` builds `dist/GGE-P2P-Joiner.zip`: the exe, the join launcher and
[JOINING.md](JOINING.md) rendered as `README.md`, plus `native/steam_api64.dll` if you
have one. Send that zip to whoever is joining. They drop the folder inside their game
install next to `Bin64`, run `Join.cmd`, paste your SteamID64 and connect to
`127.0.0.1`. Nothing else is needed on their side.

## Commands

```
ggxnet root    [DIR]                                    remember/print the game folder
ggxnet panel   [--root DIR] [--port 8099] [--no-open]   settings panel
ggxnet verify                                           prove everything testable alone
ggxnet host    [--allow id,id] [--server-port 3555]     host-side tunnel
ggxnet join    --peer <steamid64> [--local-port 3555]   join-side tunnel
ggxnet join    --auto [--local-port 3555]               join the friend who is in game
ggxnet agent   [--local-port 3555]                      resident joiner: waits, then joins
ggxnet friends                                          who on your list is in game
ggxnet host --transport udp --bind 127.0.0.1:3558 --server-port 3555
ggxnet join --transport udp --connect 127.0.0.1:3558 --local-port 3555
ggxnet selftest                                         relay engine only
ggxnet steamid                                          Steam check + P2P probe
ggxnet vars                                             list editable server rules
ggxnet steamidle | steampoll                            SDK stability diagnostics
```

## Testing without a second person

`ggxnet verify` runs three stages and prints PASS/SKIP for each: the in-memory relay,
the full tunnel across **two separate ggxnet processes over real UDP sockets**, and
Steam init + P2P send.

Beyond that, you can drive the real game locally:

**1. Game loop with no tunnel at all.** Panel -> **Start dedicated server**, launch the
game, **Multiplayer -> CONNECT TO IP -> `127.0.0.1`**. If you land in the lobby, then
the settings the panel wrote, the server, and the game's connect path all work. This
is the single most useful check and needs nothing else.

**2. The whole tunnel with the real game, still on one PC.** Put the server on a
spare port so the join side can own 3555:

```
# 1. set DedicatedServerPort = 3556 in the panel, start the server
# 2. host side, forwarding to that server
ggxnet host --transport udp --bind 127.0.0.1:3558 --server-port 3556
# 3. join side, listening on the port the game expects
ggxnet join --transport udp --connect 127.0.0.1:3558 --local-port 3555
# 4. in game: CONNECT TO IP -> 127.0.0.1
```

That path exercises real ENet traffic through both tunnel processes and the game's
own netcode. The only piece it skips is Valve's transport.

**3. What genuinely needs a second Steam identity.** P2P is addressed by SteamID, so
one account cannot talk to itself. The cheapest options are a free second account on a
second Windows user session or a VM, a spare laptop, or one friend for five minutes.
Nothing else in the tool needs them.

If it turns out app 243800 has P2P disabled on Valve's side, `--transport udp` is
already the fallback: run the host side on any machine with a reachable UDP port (a
forwarded port, or a cheap relay/VPS) and point joins at it. Same tool, same panel,
no Steam transport.

## The bundled Steam library

`native/steam_api64.dll` is Valve's current redistributable (`SteamNetworking006`,
shipped inside the Steamworks SDK, obtained here via the `Facepunch.Steamworks.Library`
NuGet package). The tool prefers it over the game's 2013 DLL because that old build
faults when polled repeatedly in a long-lived process.

It is **not committed to this repository** — it is not ours to publish. Without it the
tool falls back to the `steam_api64.dll` the game already ships in `Bin64`, which works
for joining and for short runs. Drop your own copy into `native/` for the stable
hosting path; see [native/README.md](native/README.md).

`ggxnet` detects which one it loaded and reports it: `flat (modern SDK)` or
`vtable (2013 SDK)`. The legacy path still works for short runs and is kept so the
tool is useful without the newer DLL, but hosting over it is not reliable.

## What has been verified

* `ggxnet verify` — in-memory relay, **two separate processes over real UDP sockets**
  with two simulated clients, and Steam init + P2P send. All three pass.
* `ggxnet selftest` — two isolated client streams plus a 1905-byte datagram relayed
  through the full host/join tunnel pair. **Passes.**
* Steam init on app 243800 with both DLLs; entry points resolved and a P2P send
  accepted (`P2P send path OK via flat (modern SDK)` / `via vtable (2013 SDK)`).
* `host` and `join` each stayed alive for 10 s under the modern DLL, with the Steam
  callback pump enabled at 60 Hz.
* The panel: page renders (58 inputs, 61 config vars), save returns 303, the value is
  written, the var count is unchanged (142 -> 142), and the `.xml.orig` backup appears.
* The real game connecting to the server the panel starts (`Multiplayer -> CONNECT TO
  IP -> 127.0.0.1`) and reaching the lobby. **Confirmed in play**, so the config the
  panel writes, the dedicated server launch and the game's direct-connect path are all
  good.

## What has not been verified

* A real two-machine, two-account Steam P2P session. Transport, interface binding,
  relay flag and session acceptance are in place, but actual cross-machine delivery
  is unproven here.
* Whether app 243800 has P2P enabled on Valve's side. The game imports
  `SteamNetworking`, which strongly suggests it does.
* The game talking *through the tunnel* (rather than straight to a local server).
  The transport below the game is verified; the game-over-tunnel hop is not.
* The game's own version check (`MULTIPLAYER_WRONG_VERSION`) still requires identical
  builds, and its DLC checks are untouched.

## Rebuilding

```
cd GGXNet
cargo build --release --offline
copy target\release\ggxnet.exe ggxnet.exe
```

No external crates, so it builds without network access.
`tools/pe_inspect.py` and `tools/dump_syms.py` are the PE/export dumpers used for the
analysis in ARCHITECTURE.md.
