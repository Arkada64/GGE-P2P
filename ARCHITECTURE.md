# GasGuzzlers Extreme - how the networking actually works

Everything here was read out of the shipped binaries and data files. No source was
available, so each claim lists the artefact it came from.

## Binary map

| File | What it is |
| --- | --- |
| `GasGuzzlers.exe` | Thin launcher host. Imports 81 symbols from `GasGuzzlersPlugin.plugin`, 1 from `Net.dll`. |
| `GasGuzzlersPlugin.plugin` | The whole game. A DLL with **26,314 exports** - every class and method name is decorated and readable. |
| `GGDedicatedServer.exe` | Same plugin, server entry point. |
| `Net.dll` | Networking, 204 exports: `CNet`, `CHost`, `CClient`, `CServer`, `CHostCallbacks`. |
| `Engine.dll` | PranaEngine: rendering, GUI, scene graph, console. |
| `DefaultPlugin.plugin` | Engine-side services used by the game plugin. |

Decorated exports mean the class layouts are largely known. `Net.dll` alone gives
`CNet::CreateHost`, `CClient::ConnectToServer`, `CServer::GetMaxNumberOfClients`,
`CHostCallbacks::EventReceiveCallback`, `SNetworkAddress`, `SServerDesc3Packet`,
`SNatPacket`, `SObseleteServer`, `CNetUtil`. That is the entire session API of the
game, not a guess.

## Net.dll is an ENet wrapper

Evidence:

* Exports carry `_ENetEvent` in their signatures: `?OnEventConnect@CClient@CNet@@MEAA?AW4Result@@PEAU_ENetEvent@@@Z`.
* `Data/GasGuzzlers/Networking/ClientSettings.xml` holds `numberOfChannels`, `incomingBandwidth`, `outgoingBandwidth`, `numberOfClients` - exactly the arguments of `enet_host_create`.
* Imports are `WS2_32` (raw Winsock) plus `timeGetTime` / `timeBeginPeriod`, the classic ENet dependency pair. No HTTP, no TCP, no third-party transport.
* Channel type enum in `SendPacket@CClient` is passed as a separate `EChannelType` argument.

**Consequence:** all gameplay traffic is ENet datagrams over UDP. Connection state,
sequencing and reliability live inside ENet and are end-to-end between client and
server. Nothing in the protocol depends on the two machines being directly
reachable - only that UDP datagrams flow between them.

That single fact is what makes a tunnel viable. No packet format had to be reversed.

## Server discovery

The server reads its settings from the per-user file, **not** from the one next to the
exe. Its own log says so:

```
User config: C:\Users\<you>\Documents\Gamepires\GasGuzzlersExtreme\GGDedicatedServer.xml
Loading config file: C:\Users\<you>\Documents\Gamepires\GasGuzzlersExtreme\GGDedicatedServer.xml
```

`Bin64/GGDedicatedServer.xml` is the shipped template, used once to seed that file, so
editing it has no effect at runtime. Contents of the user config:

```xml
<VarSet name="Network">
  <Var name="MasterServerHost" value="85.94.70.130" />
  <Var name="MasterServerPort" value="3553" />
  <Var name="DedicatedServerPort" value="3555" />
  <Var name="ReportToMasterServer" value="1" />
  ...
```

So: servers register with a master on UDP 3553, clients ask the same master for the
list, then connect straight to the server on UDP 3555. The master is dead, which is
why the server browser is empty and why the old workflow needed a forwarded port.

The plugin confirms the flow with these literals:

* `Connecting to master server: %s:%d`
* `NAT: Contacting master server %s:%u. Attempt #%u`
* `NAT: Received response from master server %s:%u.`
* `Net_ServerList`, `Net_MasterServer`, `Get server list from master server`
* `CNetManagerClient::ConnectToServer %s:%u.`
* `SendDedicatedServerReportToMasterServer`, `UpdateDedicatedServerReportToMasterServer`

The master also performed **NAT punch-through** (`SNatPacket`, `Net_ForceNATPT`,
`FinishWithNATPunchThroughUI`). That is the second reason a forwarded port was
needed once it disappeared: no rendezvous service, no hole punching.

## The client already supports direct connect

This was the most important find, because it means no menu has to be patched:

* `Data/GasGuzzlers/StringTables/MainStringTable.loc` contains
  `MULTIPLAYER_ENTER_IP` = **"CONNECT TO IP"** and `MULTIPLAYER_CAPTION_ENTER_IP` = "ENTER IP".
* `CMultiplayerOptionsHostControl::ConnectToServer(const char*, uint port, uint, bool)`
  is the handler behind it; `connectToAddress` and `connectToPort` are its config vars.
* Console commands exist too: `Net_Connect`, `Net_JoinServer`, `Net_Disconnect`,
  `Net_ForceNATPT`, `Net_ServerList`, `Net_Debug`.
* `ConsoleAutoExec` and `ConsoleAutoExecGame` in the config can run console commands
  automatically at startup.

So the join side is: point the game at a loopback address and let the tunnel carry it.

## What the Steam `connect` value has to say

Steam hands the host's `connect` rich-presence value to a friend's client in two
ways, and the game reads it in two different places:

* **game closed** — Steam appends the value to the command line, so it has to be a
  CryEngine command: `+connect <address>`.
* **game running** — Steam delivers `GameRichPresenceJoinRequested_t`, and
  `GasGuzzlersPlugin.plugin` parses it at `0x1801d62f0`:
  `sscanf(connect + 8, "%u:%u", &ip, &port)` followed by `Net_Connect(ip, port)`
  (`0x1801d1850`). It skips the eight characters of `+connect` and needs two
  *numbers*; if `sscanf` returns anything other than 2 it returns without
  connecting. A dotted address yields one number, so the handler silently does
  nothing — which is exactly what "accepting an invite with the game open does
  nothing" looked like.

`0x18021bdb0` is the game's own presence publisher: in its hosting state it builds
`"+connect %u:%u"` from the packed address in its net object and calls
`ISteamFriends::SetRichPresence("connect", …)`. So the published value has to be
`+connect <packed-ipv4>:<port>`, and `ggxnet reach` prints the string it will send.

## Controllers

`Engine.dll` imports `XINPUT9_1_0.dll` (`XInputGetState`, `XInputSetState`,
`XInputGetCapabilities`) and `DINPUT8.dll` (`DirectInput8Create`). The XInput import is
the path the engine's pad code uses, so a DLL with that name in `Bin64` is what the
game loads instead of the system one. This repo builds `xinput9_1_0.dll`: it forwards
every call to `System32\xinput1_4.dll` and adds a HID-gamepad reader (`hidpad.rs`) for
the pads Windows never puts in XInput at all.

The pad used here (`045e:02ff`) declares its axes with logical minimum 0 and maximum
`-1`, which in HID means a *signed* 16-bit field (`-32768..32767`, resting at zero),
not an unsigned `0..65535`. Scaling it the unsigned way puts every stick at full lock
at rest — the car accelerates and reverses at once and nothing else registers. The
range and each stick's real neutral are therefore taken from the descriptor and the
pad's first report rather than assumed.

## Steam is already half-wired

`GasGuzzlersPlugin.plugin` imports from `steam_api64.dll`:

```
SteamAPI_Init            SteamNetworking        SteamGameServer_Init
SteamAPI_RunCallbacks    SteamUserStats         SteamGameServer_RunCallbacks
SteamFriends             SteamApps              SteamGameServer_Shutdown
```

The shipped DLL is an older Valve build that requests **`SteamNetworking005`** and
**`SteamUser017`** (version strings are embedded in the DLL). It exports the legacy
accessors (`SteamNetworking`, `SteamUser`) rather than the post-1.42
`SteamAPI_ISteamNetworking_*` flat wrappers, so the tool calls the interface vtable
directly:

| Index | Method |
| --- | --- |
| 0 | `SendP2PPacket` |
| 1 | `IsP2PPacketAvailable` |
| 2 | `ReadP2PPacket` |
| 3 | `AcceptP2PSessionWithUser` |
| 6 | `AllowP2PPacketRelay` |

`AllowP2PPacketRelay(true)` matters: it lets Valve's relay network carry the traffic
when both peers are behind symmetric NAT, which is the case that plain hole punching
cannot solve.

App id is **243800** (`Bin64/steam_appid.txt`).

## The server is the same code as the client

`GasGuzzlersPlugin.plugin` contains `CNetManagerServer`, `CNetLobbyServerScene`,
`CNetworkLobbyServerScene`, `Net_StartLobby`, `Net_AddAIPlayerByIndex`,
`Net_SetCurrentMap` ... including in the copy loaded by the player client. The
server role is selected at runtime, not by a different binary, and the host transport
is built from `Data/GasGuzzlers/Networking/ServerSettings.xml` while the client uses
`ClientSettings.xml`.

This means a listen server is *possible* in principle, but it is not exposed in the
menus, so GGXNet drives the shipped `GGDedicatedServer.exe` instead - supported,
unchanged, and identical on every player's install.

## What is still unsolved

* **Master server protocol.** `SServerDesc3` / `SServerDesc3Packet` are opaque
  structs; their field order was not recovered. A replacement master would need that
  (or disassembly work) before the in-game browser could work without the tunnel.
* **In-game menu code.** Scenes, controls and layout are compiled C++ in
  `GasGuzzlersPlugin.plugin`. There is no data-driven menu definition to edit, so the
  settings UI is the game's own launcher, opened by this tool, rather than a new in-game
  screen.
* **DLC gating.** `CGameScene::CreateGame - DLC(s) missing` and
  `DoNotUseFMFDLC` / `DoNotUseFMZDLC` exist; this tool does not attempt to bypass
  ownership checks.
* **Version handshake.** `MULTIPLAYER_WRONG_VERSION` means every player must run the
  same build.
