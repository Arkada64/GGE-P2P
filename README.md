# GGXNet

Steam-native multiplayer for **GasGuzzlers Extreme** (app id 243800). No port
forwarding, no master server (the original one has been dead for years), no IP
addresses to type, and no console windows.

How this was worked out, with the evidence for each claim, is in
[ARCHITECTURE.md](ARCHITECTURE.md). What a joining player needs is in
[JOINING.md](JOINING.md).

## What it does

* **No port forwarding.** The game's UDP traffic is carried over Steam P2P, including
  Valve's relay network for pairs behind symmetric NAT. Both ends sit on
  `127.0.0.1`, which is the only address anyone ever types.
* **One-button hosting.** *Go live* saves your rules, starts `GGDedicatedServer.exe`
  and starts the tunnel — both without console windows.
* **A UI for server-only rules.** Laps, mode, win conditions, bots, votes, rubber
  banding, admin list, DLC content and the rest of the `Network` VarSet, with typed
  controls instead of hand-editing XML. Your settings persist between runs.
* **Joining needs nothing installed.** *Go live* asks your router for a UDP port
  mapping, confirms it from the outside with STUN, and publishes the resulting public
  address as your Steam `connect` command line — `+connect <packed-ip>:<port>`, the
  exact string the game's own hosting code builds (`+connect %u:%u`). A friend clicks
  **Join Game** and their untouched game dials you directly, whether it was closed
  (Steam launches it with that command line) or already open (the game's own join
  handler parses the same string).
* **Agent fallback for double NAT.** Where no port can be opened (CGNAT, or a router
  that refuses UPnP) the resident agent still carries the same **Join Game** click
  over Steam P2P, with nothing to type.

Nothing in the game install is modified except, only if you ask for it, the optional
controller shim described below. The rules live in the file the engine really
reads — `%USERPROFILE%\Documents\Gamepires\GasGuzzlersExtreme\GGDedicatedServer.xml` —
and the first save leaves a `.xml.orig` backup. `Bin64\GGDedicatedServer.xml` is only the
shipped template and is left alone. The tool does not have to live inside the game
folder.

## Requirements

* Windows x64, Steam running and signed in, owning app id **243800**.
* The game installed. Run `ggxnet root "C:\path\to\GasGuzzlersExtreme"` once, or let
  `Host a game.cmd` ask for it on first run — it is remembered next to the exe.
* Rust only if you want to rebuild. A prebuilt `ggxnet.exe` is included.
* Any DLC content the server uses must be owned by **every** player, not just the host.

## Controllers

The engine imports exactly one controller API — `xinput9_1_0.dll` — so a newer pad that
Windows presents as a plain HID gamepad (DualSense, DualShock, Switch Pro, 8BitDo and
most third-party "Xbox" pads) never reaches the game at all, and the ones that do reach
it can arrive with the wrong mapping. `ggxnet pad --install` puts a replacement
`Bin64\xinput9_1_0.dll` next to the game. Every call is forwarded to the real XInput
first, so a pad that already worked keeps working, and any HID gamepad is additionally
decoded by its own HID usages into a proper XInput pad — sticks, triggers, d-pad and
buttons, no per-model table.

```
ggxnet pad              what Windows has, and whether the shim is installed
ggxnet pad --verbose    every axis the pad declares, with its raw range
ggxnet pad --watch      5 s of live decoded state (move the sticks)
ggxnet pad --install    copy the shim in and write Bin64\pad.ini
ggxnet pad --remove     take it out again
```

`Bin64\pad.ini` holds the only things pads disagree about: which XInput slot the virtual
pad answers on (`index=0` by default — Steam Input's virtual pad occupies 0 and 1 and
this game does not read it, `auto` takes the first free slot instead), the deadzone, Y
inversion, and `trigger_mode` for a pad whose single spare axis is one trigger or both.
`log=1` writes what the game is fed to `Bin64\pad.log`, which is the quickest way to
report a pad that still misbehaves. Stick neutral and the signed/unsigned axis range
are taken from the pad's own reports, so nothing has to be configured for that.

Nothing in the game's code is patched: it calls the same four XInput functions and never
knows the difference.

## Hosting

1. Run **`Host a game.cmd`**. The settings page opens at `http://127.0.0.1:8099/`.
2. Set your rules. Optional: fill **Players allowed in**, and switch off **Full Metal
   Frenzy / Zombie content** if anyone joining does not own those DLCs. The switches
   map straight onto the server's own `DoNotUseFMFDLC` / `DoNotUseFMZDLC` variables.
3. Press **Go live**. The panel opens the port and shows the address it published, or
   says why it could not. Then start the game: **Multiplayer → CONNECT TO IP →
   `127.0.0.1`**. The invite goes live when the game appears and is withdrawn when you
   close it, so Steam's Play button keeps working in between.

## Joining

If the host's panel shows a public address under **Friends join with**, do nothing:
click **Join Game** next to their name in Steam and the game opens connected. The
host's router forwards the traffic; there is no agent, no kit and no address to type.

Only when the host's panel says it could not open a port — their ISP puts them behind
a NAT they do not control — do you need the agent: **`Install Agent.cmd`** once, a
per-user autostart entry, no admin rights. After that, **Join Game** works the same way.

The agent binds `127.0.0.1:3555` and idles. It only asks Steam who is hosting when the
game actually sends its first packet, so no host has to be configured in advance.
**CONNECT TO IP → `127.0.0.1`** works identically if the Steam button is missing.

`Join a game.cmd` is the no-install option: keep its window open and press Enter.
`ggxnet join --peer <steamid64>` is for a public session where you are not Steam
friends.

## Settings that look like they did not stick

The dedicated server keeps its rules in memory and writes them back to
`Documents\Gamepires\GasGuzzlersExtreme\GGDedicatedServer.xml` when it exits. So saving
while a server is running used to mean the next time that server quit it overwrote the
save with its old rules - which is exactly what "the panel did not keep my settings"
looks like. A save now stops the server first (including one the panel did not start),
waits for the port to be released, writes the file, and starts the server again, telling
you if it failed to come back.

One thing no file can set: **team play versus free for all**. The dedicated server's own
variable list has no team/game-type entry - it is session state that only the in-game
vote changes - so pick it with a vote once after the server comes up.

## Where the game is

```
ggxnet root                       # print the remembered folder
ggxnet root "C:\...\GasGuzzlersExtreme"
```

Only `panel`, `host`, `vars` and `verify` need the install at all. The agent, `join`,
`friends` and the autostart installer run from any folder.

## Commands

```
ggxnet root    [DIR]                                    remember/print the game folder
ggxnet panel   [--root DIR] [--port 8099] [--no-open]   settings panel
ggxnet verify                                           prove everything testable alone
ggxnet host    [--allow id,id] [--server-port 3555]     host-side tunnel
ggxnet join    --peer <steamid64> [--local-port 3555]   join-side tunnel
ggxnet join    --auto [--local-port 3555]               join the friend who is in game
ggxnet agent   [--local-port 3555]                      resident joiner: waits, then joins
ggxnet agent   --install | --uninstall                  start with Windows, or stop that
ggxnet friends                                          who on your list is in game
ggxnet host --transport udp --bind 127.0.0.1:3558 --server-port 3555
ggxnet join --transport udp --connect 127.0.0.1:3558 --local-port 3555
ggxnet selftest                                         relay engine only
ggxnet steamid                                          Steam check + P2P probe
ggxnet vars                                             list editable server rules
ggxnet steamidle | steampoll                            SDK stability diagnostics
```

## Packaging a kit for someone else

`pack-joiner.cmd` builds `dist/GGE-P2P-Joiner.zip`: the exe, `Join a game.cmd`,
`Install Agent.cmd`, `Uninstall Agent.cmd`, [JOINING.md](JOINING.md) as `README.md`,
and `native/steam_api64.dll`. Send that zip to whoever is joining.

## Testing without a second person

`ggxnet verify` runs three stages and prints PASS/SKIP for each: the in-memory relay,
the full tunnel across **two separate ggxnet processes over real UDP sockets**, and
Steam init + P2P send.

Beyond that, you can drive the real game locally:

**1. Game loop with no tunnel at all.** Press **Go live**, launch the game,
**Multiplayer → CONNECT TO IP → `127.0.0.1`**. Landing in the lobby proves the settings
the panel wrote, the server launch and the game's connect path. The single most useful
check.

**2. The whole tunnel with the real game, still on one PC.** Put the server on a spare
port so the join side can own 3555:

```
# 1. set DedicatedServerPort = 3556 in the panel, press Go live
# 2. host side, forwarding to that server
ggxnet host --transport udp --bind 127.0.0.1:3558 --server-port 3556
# 3. join side, listening on the port the game expects
ggxnet join --transport udp --connect 127.0.0.1:3558 --local-port 3555
# 4. in game: CONNECT TO IP -> 127.0.0.1
```

That exercises real ENet traffic through both tunnel processes and the game's netcode.
The only piece it skips is Valve's transport.

**3. What genuinely needs a second Steam identity.** P2P is addressed by SteamID, so one
account cannot talk to itself. A spare laptop, a VM, or one friend for five minutes.

If app 243800 turns out to have P2P disabled on Valve's side, `--transport udp` is the
fallback: run the host side anywhere with a reachable UDP port and point joins at it.

## The bundled Steam library

`native/steam_api64.dll` is Valve's current redistributable (`SteamNetworking006`,
obtained via the `Facepunch.Steamworks.Library` NuGet package). The tool prefers it over
the game's 2013 DLL, which faults when polled repeatedly in a long-lived process.

It is **not committed to this repository** — it is not ours to publish. Without it the
tool falls back to the `Bin64/steam_api64.dll` the game ships; that works for short
runs, but the resident agent can exit on the legacy path, so the joiner kit bundles it.
See [native/README.md](native/README.md).

`ggxnet` reports which one it loaded: `flat (modern SDK)` or `vtable (2013 SDK)`.

## Before you start the server yourself

`Bin64/steam_appid.txt` must exist when `GGDedicatedServer.exe` is not launched by
Steam. Without it the server's Steam context never initialises — no DLC check, no
per-client auth — and it shuts itself down after a couple of minutes, which players
experience as being kicked. The panel writes the file for you; a manual launch needs
it too.

## What has been verified

* `ggxnet verify` — in-memory relay, **two separate processes over real UDP sockets**
  with two simulated clients, and Steam init + P2P send. All three pass.
* `ggxnet selftest` — two isolated client streams plus a 1905-byte datagram relayed
  through the full host/join tunnel pair.
* Steam init on app 243800 with both DLLs, with a P2P send accepted.
* The real game connecting to the server the panel starts, reaching the lobby.
* **The game publishes its own Steam lobby**: a host shows *Invite to Game*, and a
  second person sees *Join Game* next to their name — confirmed with two accounts.
* Friend discovery: 99 friends enumerated with correct names and SteamIDs, and
  cross-app detection (`GetFriendGamePlayed`) reporting which game each is in.
* The panel: one-button launch brings up the server on 3555 plus the tunnel; both are
  spawned without console windows; page renders and saves with the `.xml.orig` backup.
* Root-free operation from outside the install: `root`, `agent --install/--uninstall`,
  `panel` and `verify` all work from an unrelated folder.

## What has not been verified

* **A completed two-machine join.** The lobby and the *Join Game* button are real, but
  whether Steam hands the joining client an address our agent can intercept — or the
  host's LAN address — is unproven. That decides whether the last piece is a redirect
  or nothing at all.
* Whether app 243800 has P2P enabled on Valve's side. The game imports
  `SteamNetworking`, which strongly suggests it does.
* The game talking *through the tunnel* rather than straight to a local server. The
  transport below the game is verified; the game-over-tunnel hop is not.
* The game's own version check (`MULTIPLAYER_WRONG_VERSION`) still needs identical
  builds.

## Rebuilding

```
cd GGXNet
cargo build --release --offline
copy target\release\ggxnet.exe ggxnet.exe
```

No external crates, so it builds without network access. Then `pack-joiner.cmd` to
rebuild the joiner kit.

`tools/pe_inspect.py` and `tools/dump_syms.py` are the PE/export dumpers used for the
analysis in ARCHITECTURE.md; `tools/probe_friends.py` is the ctypes probe that settled
the `CSteamID` return convention; `tools/set_repo_meta.py` sets this repo's description
and topics.
