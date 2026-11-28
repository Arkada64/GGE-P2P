@echo off
setlocal
cd /d "%~dp0"

if not exist "ggxnet.exe" (
  echo ggxnet.exe is missing next to this file.
  echo Re-download the joiner kit, or build it: cargo build --release --offline
  pause
  exit /b 1
)

echo.
echo   GasGuzzlers Extreme - join a friend's server
echo   -------------------------------------------
echo   * Steam must be running and signed in.
echo   * You need any DLC the host's server is using.
echo.

set "PEER="
set /p PEER=Host SteamID64 ^(17 digits^): 
if "%PEER%"=="" (
  echo No SteamID64 given - nothing to do.
  pause
  exit /b 1
)

echo.
echo Keep this window open while you play.
echo In game: Multiplayer - CONNECT TO IP - 127.0.0.1
echo.
ggxnet.exe join --peer %PEER%
echo.
echo Tunnel closed.
pause
