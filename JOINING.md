# Joining a GasGuzzlers Extreme server

Someone is hosting a game and sent you this folder. You do **not** need to forward
ports, install Rust, or edit any game files.

## Before you start

* Windows 64-bit.
* The game installed through Steam, and **Steam running and signed in** as you.
* The same game version as the host. Steam keeps you updated automatically, so this is
  only a problem if one of you has opted into a beta branch.
* **The DLC the host has enabled.** Own it on your own account, or ask them to switch it
  off - otherwise you are disconnected with `DLC required`.

## Install

1. Put this folder inside your GasGuzzlers Extreme install, next to `Bin64`.
   (`Steam -> right click the game -> Manage -> Browse local files` opens it.)
2. Leave the game **closed** for now.

Nothing is overwritten. The only file it may create is `steam_appid.txt`, which just
tells Steam's API which app this is.

## Join

1. Double-click `Join.cmd`.
2. Paste the host's **SteamID64** when asked — a 17-digit number the host sends you.
3. Leave the window open. It prints:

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
| `DLC required` in game | The host is using DLC content you do not own. Ask them to enable **Block Full Metal Frenzy** / **Block Full Metal Zombie** in their panel. |
| Kicked immediately, or `WRONG_VERSION` | Your game build differs from the host's. Verify files in Steam, or match their beta branch setting. |
| Tunnel starts, game cannot connect | Check the host has their tunnel running too, and that you pasted the right 17-digit SteamID64. |

## If the host asks you for your SteamID

Run this in the same folder to print it:

```
ggxnet.exe steamid
```

The host may add it to **Players allowed in** so your connection is accepted without
waiting for a manual approval.
