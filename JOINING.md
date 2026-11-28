# Joining a GasGuzzlers Extreme server

Someone is hosting a game and sent you this folder. You do **not** need to forward
ports, install Rust, or edit any game files.

## Before you start

* Windows 64-bit.
* The game installed through Steam, and **Steam running and signed in** as you.
* The same game version as the host. Steam keeps you updated automatically, so this is
  only a problem if one of you has opted into a beta branch.
* **Nothing to fear from Windows.** If Defender removes `ggxnet.exe` as
  `Trojan:Win32/Bearfoos.B!ml`, that is a false positive on an unsigned binary: restore it
  from Protection history, then add this folder to exclusions. It reads your game folder
  to find the install and nothing else.
* **The DLC the host has enabled.** Own it on your own account, or ask them to switch it
  off - otherwise you are disconnected with `DLC required`.

## Most of the time: nothing at all

If the host tells you their window prints an invite address, there is nothing to install
and nothing to run:

1. Your friend hosts, and their game appears in your Steam friends list.
2. Click **Join Game** next to their name.
3. The game opens and connects straight to their machine.

No agent, no folder, no address to type, no port forwarding on your side.

That works whether the game was closed or already running: closed, Steam starts it with
the host's address on the command line; running, the game's own join handler picks the
address up from Steam.

If Steam ever answers the click with *"app id specified by server is invalid"*, its own
server browser refused the hand-off before the game was told anything. The host's window
prints that address; the game's console accepts it directly:
open the console (`` ` ``) and type `connect <address>` — for example
`connect 203.0.113.7:3555`. That path skips Steam entirely.

## Otherwise: the agent

The host's window says so plainly when their router would not open a port — usually an
ISP that puts them behind a NAT they do not control. Then the agent bridges the same
click over Steam instead:

1. Put this folder wherever you like. The agent has to know where the game is; the first
   run asks once (`Steam -> right click the game -> Manage -> Browse local files` opens
   the folder), or run `ggxnet.exe root "C:\...\GasGuzzlersExtreme"`.
2. Double-click **`ggxnet.exe`** and pick **3) Set up the joiner agent**. It is running
   from that moment, and at every future login.

That is the whole setup. It is a per-user setting, so no admin rights, and it takes
effect immediately as well as at every future login.

Nothing is overwritten. The only file it may create is `steam_appid.txt`, which just
tells Steam's API which app this is.

## Join with the agent

1. Your friend hosts. You can see their game in your Steam friends list.
2. Click **Join Game** next to their name.
3. That is it — the game opens and connects. The agent was already listening, so it
   picks up the attempt and bridges it to your friend.

If Steam's button does not appear, or the game asks for an address:
**Multiplayer → CONNECT TO IP → `127.0.0.1`**. Same result, the agent handles both.

## If you would rather not install the agent

Double-click `ggxnet.exe` and pick **2) Join a friend's game** instead, and leave its
window open while you play. It connects to whichever Steam friend is hosting; to name one
yourself, run `ggxnet.exe join --peer <SteamID64>`. It prints the same information:

   ```
   [join] host peer 7656119...; the game can now connect to 127.0.0.1:3555
   ```

4. Start the game, then **Multiplayer -> CONNECT TO IP -> `127.0.0.1`**.

The tunnel runs on your own PC and listens on the port the game already expects, which
is why the address you type is always `127.0.0.1`. Keep the window open while you play;
closing it drops your connection.

## When it does not work

| What you see | What it means |
|---|---|
| `could not find the game folder` | The folder is not inside your game install, or you moved it away from `Bin64`. Move it back, or run from a command prompt with `ggxnet.exe join --peer <id> --root "C:\path\to\GasGuzzlersExtreme"`. |
| `Steam init failed` / `not logged on` | Steam is not running, or it is running as a different Windows user. Start Steam, sign in, try again. |
| `DLC required` in game | The host is using DLC content you do not own. Ask them to host without that content. |
| Kicked immediately, or `WRONG_VERSION` | Your game build differs from the host's. Verify files in Steam, or match their beta branch setting. |
| `no Steam friend is hosting` | Enter was pressed but nobody on your friends list is in the game. Get the host's SteamID64 and paste it instead, or have them start the tunnel first. |
| `several friends are in game` | More than one is hosting. Rerun and paste the SteamID64 of the one you want. |
| Tunnel starts, game cannot connect | Check the host has their tunnel running too, and that the SteamID64 is the right one. |

## If you are joining someone who is not on your friends list

A public session has no Steam **Join Game** button to click, so the host has to tell you
their SteamID64. Run `ggxnet.exe join --peer <their id>` and keep it open; everything
else works the same. The host can print their own with `ggxnet.exe steamid`.
