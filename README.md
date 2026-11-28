# GGXNet

Steam multiplayer for **GasGuzzlers Extreme** (app id 243800): the game's own dedicated
server, configured in the game's own launcher, with friends joining by clicking **Join
Game** in Steam — no port forwarding, no master server (the original one has been dead for
years), no IP addresses to type.

> ## Experimental
>
> This is a community project against a 2013 game, built by reading its binaries. It
> works — people have played races through it — but it is **not** a product:
>
> * Steam can change how it hands a joining client its server address at any time.
>   When that happens nothing connects until this repo catches up.
> * The controller shim is **highly experimental** — see [Controllers](#controllers-highly-experimental).
> * Nothing here is supported by Gamepires or Valve.
>
> The honest list of what has and has not been proven is at the bottom of this file.

## Installation

There is nothing to install, nothing to run as administrator, and nothing for a joining
player to set up. `ggxnet.exe` in this repository is the whole tool: no runtime, no Rust,
and it does not have to live inside the game folder.

1. **Download.** Use **Code → Download ZIP** on this page (or the release zip), or
   `git clone https://github.com/Arkada64/GGXNET.git`, and unpack it wherever you keep
   tools. The host needs this; a friend usually needs nothing — see
   [what friends need](#what-friends-need-to-download-usually-nothing).
2. **Double-click `ggxnet.exe`.** The menu is the whole interface: **1** host a game,
   **2** join a friend's, **3** joiner agent (fallback only), **4** where the game is
   installed, **5** stop a server left running, **q** quit. Every item is also a command,
   for shortcuts and scripts: `ggxnet.exe launch`, `join --auto`, `agent --install`,
   `root --ask`, `stop`.
3. **Host: pick 1.** It finds the game through Steam's own library list — extra library
   folders and other drives included — and the very first run shows the folder it found,
   so Enter keeps it. That answer is saved in `root.txt` next to the exe and is never
   asked again; change it later with **4** or `ggxnet.exe root --ask`. Only when Steam
   cannot say where the game is does it ask you to paste the folder that contains
   `Bin64`. The game's own **Dedicated Server Launcher** then opens: set your rules there,
   press **Start**, and leave the tool's window open. Start GasGuzzlers and pick
   **Multiplayer → CONNECT TO IP → `127.0.0.1`**.
4. **Invite.** Leave the game open: the address Steam hands to a friend's **Join Game** is
   published while GasGuzzlers is running and withdrawn when you close it, so Steam's Play
   button keeps working in between. The launcher closing itself right after **Start** — it
   prints `Failed to initialize ArxControl. Error code: 4.` — is normal: the server it
   started keeps running and the tool carries it.
5. **Stopping.** Closing the tool's window, or Ctrl-C in it, takes the server it started
   down with it. If an earlier run left one behind (the symptom is port 3555 already in
   use, or a launch that connects nothing), **5** or `ggxnet.exe stop` clears it. Launching
   while a server is already up attaches to that one instead of starting a second.
6. **Updating.** Replace the files with the new download but keep `root.txt` — that is
   where your game folder is remembered.

Windows SmartScreen warns about an unsigned executable the first time; **More info → Run
anyway**. A window started by double-clicking waits for Enter before it closes, so an error
cannot vanish before you have read it.

### What friends need to download (usually nothing)

| Who | What they download |
| --- | --- |
| Host | this repository, `ggxnet.exe` is the whole thing |
| Friend, normal case | **nothing** — Steam and the game, then **Join Game** |
| Friend, only when the host's port cannot be opened | `GGE-P2P-Joiner.zip` (built by `ggxnet.exe pack`) or this repository |

The joiner agent is a fallback, not a step. Without it, a friend just clicks **Join Game**:
this tool opens the host's port through the router itself (UPnP / NAT-PMP) and checks from
the internet whether that worked before it prints an invite address. Only when it reports
that no address is reachable — CGNAT, a router that refuses UPnP, a locked-down network —
does the joining side need the kit: run `ggxnet.exe`, pick **3) Joiner only** once, and
from then on their **Join Game** clicks travel over Steam's relay instead. That, and what to
do when nothing connects, is in [JOINING.md](JOINING.md), which is also what the kit
contains.

### When Defender calls it a trojan

It happens: Defender removes `ggxnet.exe` as `Trojan:Win32/Bearfoos.B!ml`. The `!ml` suffix
means a machine-learning guess, not a known payload, and this binary trips it because it is
unsigned, freshly built and does things that look alarming out of context — it enumerates
processes, reads the UDP socket table, writes a per-user autostart entry for the joiner
agent, and loads Valve's `steam_api64.dll` by path. It does not install a service, inject
into another process, or touch anything outside the game's own config and `Bin64`.

Check what you have, then unblock it:

1. `certutil -hashfile ggxnet.exe SHA256` prints
   `1ffc8bd2987f7423835e02e2e0766eee1ca36c0a90e21997c7f791b0eaff53a4` for the build
   committed with this README; the build reported to Microsoft as a false positive was
   `1b2b2ee5c1432cd8004285f5f4372de07ebef2d94d7f68d172918f2269410d6a`. A different hash
   means a different build, not necessarily a bad one — rebuild from source if you want
   certainty.
2. Windows Security → **Virus & threat protection** → **Protection history** → the
detection → **Actions → Restore** (and *Allow on device*).
3. **Manage settings → Exclusions → Add → Folder** and pick the folder holding
   `ggxnet.exe`. Defender will then leave it and the joiner kit alone.

Please also report it as a false positive — **Software developer → incorrectly detected**
at <https://www.microsoft.com/en-us/wdsi/filesubmission> with that hash. Heuristic
signatures are fixed from those reports, which is the only way this stops happening for
everyone else who downloads it.

The optional controller shim (`xinput9_1_0.dll`) is included too, but it is not needed for
multiplayer: see [Controllers](#controllers-highly-experimental).

## How it works, and what "modded" means here

Nothing in the game's networking is replaced. `Net.dll` is the original ENet-over-UDP
implementation, the executables are untouched, and the game still talks to a normal
dedicated server. Three existing mechanisms are combined instead:

1. **The dedicated server that ships with the game.** `GGDedicatedServer.exe` is the real
   thing, started with its real config
   (`%USERPROFILE%\Documents\Gamepires\GasGuzzlersExtreme\GGDedicatedServer.xml`). Every
   rule the launcher writes is one variable of that file — no game data is patched, so a
   server started this way is byte-for-byte a stock server.
2. **The Steam `connect` value.** A host's Steam presence string is what a friend's Steam
   client hands to the game when they press **Join Game**. The game's own hosting code
   builds `+connect %u:%u` (a packed IPv4 and a port), its code path for that string runs
   `sscanf` and dials the address — so that is exactly what this tool publishes, with an
   address that reaches the host. This is why a joining player needs nothing installed.
3. **A loopback tunnel.** The game always talks to `127.0.0.1`; a small relay moves those
   UDP datagrams over Steam P2P (including Valve's relay network for pairs behind
   symmetric NAT) to the host's server, giving each peer its own socket so ENet's
   per-client sessions stay separate. Where no port can be opened at all — CGNAT, or a
   router that refuses UPnP — the joiner's resident agent carrying the same **Join Game**
   click over P2P is the fallback.

"Modded" therefore means: the stock server driven by its own launcher, a correct presence
string, and a relay. The evidence for each claim, with addresses and offsets, is in
[ARCHITECTURE.md](ARCHITECTURE.md).

The only optional change to game files is `Bin64\xinput9_1_0.dll`, installed deliberately
with `ggxnet pad --install` and removed with `ggxnet pad --remove`. It is not needed for
multiplayer.

## What it does

* **Hosting in the game's own launcher.** Menu option 1 opens the Dedicated Server
  Launcher the game ships. Press Start there and the tool takes over: opens the port if
  it can, publishes the invite, keeps the tunnel up, and lets go when you stop.
* **Joining needs no setup.** Click **Join Game**; the game opens connected whether it
  was closed or already running.
* **The whole rule set, where it belongs.** Laps, mode, win conditions, bots, votes,
  rubber banding, admin and ban lists and the rest live in the server's own config, set in
  the launcher. `ggxnet vars` lists every one with its type and what it does.
* **No port forwarding.** Hosting falls back to the resident agent when the router will
  not cooperate.

## Requirements

* Windows x64, Steam running and signed in, owning app id **243800**.
* The game installed. It is found automatically through Steam's own library list
  (including extra library folders), and the first run confirms the folder it found, so
  Enter is enough. Only if that guess fails does it ask you to paste a path, or pass one
  with `ggxnet.exe root "C:\path\to\GasGuzzlersExtreme"` — either is remembered next to
  the exe.
* Rust only if you want to rebuild. A prebuilt `ggxnet.exe` is included.
* Any DLC content the server uses must be owned by **every** player, not just the host.

## Hosting

1. Run `ggxnet.exe` and pick **1) Host a game** (or `ggxnet.exe launch`). The game's own
   **Gas Guzzlers Dedicated Server Launcher** opens — server name, password, laps, port,
   master-server registration, the same screen the game ships.
2. Set the rules there and press **Start**. Leave the tool's window open: it notices the
   server, finds the port it actually bound, opens it on the router, prints the invite
   address and keeps the Steam tunnel up.
3. Start GasGuzzlers and pick **Multiplayer → CONNECT TO IP → `127.0.0.1`**. The tunnel
   only runs while GasGuzzlers is open — that is what keeps Steam's Play button usable on
   the host's own machine, since holding the app id makes Steam report the game as
   already running. The invite goes live with the game; close the game and the tool
   closes the tunnel and withdraws the invite.

The launcher closes itself after **Start** with `Failed to initialize ArxControl. Error
code: 4.` That message is the launcher's own phone-remote feature giving up, not the
server: it has already handed the server to Windows and finished. The tool stays, because
the server outlives it — closing the tool's window (or Ctrl-C) now stops that server too,
and `ggxnet.exe stop` clears out anything an earlier run left behind, which otherwise
holds port 3555 and makes the next launch fail to bind. Launching while a server is
already up attaches to it instead of starting a second one.

If someone joining does not own Full Metal Frenzy or Zombie content, the server has to run
without it: with the server stopped, set `DoNotUseFMFDLC` / `DoNotUseFMZDLC` to `1` in
`%USERPROFILE%\Documents\Gamepires\GasGuzzlersExtreme\GGDedicatedServer*.xml` (the launcher
numbers its files, so it is the newest one; `ggxnet vars` prints which). The launcher has
no switch for those two, and this tool no longer writes that file.

## Joining

If the host's window prints an invite address, do nothing: click **Join Game** next to
their name in Steam and the game opens connected.

Only when the host's window says it could not open a port do you need the agent: pick
**3) Set up the joiner agent** in `ggxnet.exe` once — a per-user autostart entry, no admin
rights, running from that moment. It binds `127.0.0.1:3555` and idles, asking Steam who is
hosting only when the game sends its first packet. **CONNECT TO IP → `127.0.0.1`** works
identically if the Steam button is missing.

Picking **2) Join a friend's game** is the no-install option: keep its window open while you
play. The joiner's side is described in [JOINING.md](JOINING.md).

## Controllers (highly experimental)

**Optional, and the least proven part of the project.** Turn it on with
`ggxnet pad --install`; it is not required for multiplayer and multiplayer works without
it. If your pad already behaves, leave this off.

The engine imports exactly one controller API — `xinput9_1_0.dll` — so a modern pad that
Windows presents as a plain HID gamepad (DualSense, DualShock, Switch Pro, 8BitDo and most
third-party "Xbox" pads) never reaches the game, and older pads can arrive with the wrong
mapping. The shim sits at `Bin64\xinput9_1_0.dll`, forwards every call to the real XInput
first, and additionally decodes any HID gamepad's own HID usages into a proper XInput pad
(sticks, triggers, d-pad, buttons) with no per-model table. It takes XInput slot 0 by
default because Steam Input's virtual pad occupies 0 and 1 and this game does not read it.

```
ggxnet pad              what Windows has, and whether the shim is installed
ggxnet pad --verbose    every axis the pad declares, with its raw range
ggxnet pad --watch      5 s of live decoded state (move the sticks)
ggxnet pad --install    copy the shim in and write Bin64\pad.ini
ggxnet pad --remove     take it out again
```

Known limits, stated plainly:

* A pad that works natively can still be mapped slightly differently by this decoder.
  `ggxnet pad --remove` puts the stock DLL back at any time.
* `Bin64\pad.ini` is the escape hatch: XInput slot (`index`), deadzone, Y inversion,
  `trigger_mode` for pads with one combined trigger axis, and `log=1` to write what the
  game is fed to `Bin64\pad.log`.
* Axis ranges and stick neutral come from the pad's own reports, including descriptors
  that declare signed (`0..-1`) axes.
* Anti-cheat, other games and non-XInput APIs are unaffected: it is a per-game file.

## What has been verified

* `ggxnet verify`: the in-memory relay, **two separate processes over real UDP sockets**
  with two simulated clients, and Steam init + P2P send — all pass.
* The real game connecting to the dedicated server, reaching the lobby.
* **Players joining each other's games through this tool, in races.**
* The game publishes its own Steam lobby: a host sees *Invite to Game*, a second account
  sees *Join Game*.
* Launcher launch and port discovery, and the invite string parse (`+connect` packed
  address, proven in the binaries).
* The controller shim loading, forwarding real XInput pads, and serving a HID pad on the
  slot the game reads.

## What has not been verified

* Every router, ISP and NAT combination. Double-NAT hosts may still need the fallback.
* Steam's behaviour across client updates, and whether app 243800 keeps P2P enabled.
* The controller shim across pad models: verified with one pad, decoded generically for
  the rest.

## Commands

```
ggxnet                                                  no arguments: the menu
ggxnet root    [DIR] [--ask]                            remember/print/ask the game folder
ggxnet launch                                           the game's launcher + tunnel
ggxnet stop                                             stop server/launcher left running
ggxnet verify                                           prove everything testable alone
ggxnet host    [--server-port 3555]                     host-side tunnel
ggxnet join    --peer <steamid64> [--local-port 3555]   join-side tunnel
ggxnet join    --auto [--local-port 3555]               join the friend who is in game
ggxnet agent   [--local-port 3555]                      resident joiner: waits, then joins
ggxnet agent   --install [--start] | --uninstall          with Windows (and run now), stop that
ggxnet friends                                          who on your list is in game
ggxnet pad     [--install|--remove|--watch|--verbose]   optional controller shim
ggxnet pack                                             rebuild the joiner kit in dist/
ggxnet host --transport udp --bind 127.0.0.1:3558 --server-port 3555
ggxnet join --transport udp --connect 127.0.0.1:3558 --local-port 3555
ggxnet selftest                                         relay engine only
ggxnet steamid                                          Steam check + P2P probe
ggxnet vars                                             list editable server rules
ggxnet steamidle | steampoll                            SDK stability diagnostics
```

`--transport udp` is the manual fallback: run the host side anywhere with a reachable UDP
port and point joins at it.

## Repository layout

```
src/            the tool (no external crates; cargo build --release --offline)
src/launcher.rs hosting: open the game's launcher, attach to the server it starts
src/netcfg.rs   read the dedicated server's config (rules list, game port)
src/reach.rs    UPnP / NAT-PMP / STUN: can the internet dial this port?
src/tunnel.rs   the Steam P2P relay
src/lib.rs      the controller shim, built as xinput9_1_0.dll
src/hidpad.rs   HID gamepad decoding for the shim
native/         place Valve's steam_api64.dll here (not committed - see native/README.md)
tools/          analysis and maintenance scripts (PE dumper, repo metadata)
ggxnet.exe      the prebuilt tool; double-click for the menu
```

## Rebuilding

```
cd GGXNet
cargo build --release --offline
copy target\release\ggxnet.exe ggxnet.exe
copy target\release\xinput9_1_0.dll xinput9_1_0.dll
```

No external crates, so it builds without network access. `ggxnet.exe pack` rebuilds the
joiner kit in `dist/`.

`native/steam_api64.dll` is Valve's current redistributable (`SteamNetworking006`); the
tool prefers it over the game's 2013 DLL, which faults when polled repeatedly in a
long-lived process. It is **not committed** — it is not ours to publish. Without it the
tool falls back to the `Bin64/steam_api64.dll` the game ships. `ggxnet` reports which one
it loaded: `flat (modern SDK)` or `vtable (2013 SDK)`.

`Bin64/steam_appid.txt` must exist when `GGDedicatedServer.exe` is not launched by Steam:
without it the server's Steam context never initialises and it shuts itself down after a
couple of minutes. The tool writes that file for you.
