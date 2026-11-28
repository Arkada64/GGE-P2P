@echo off
setlocal
cd /d "%~dp0"

if not exist "ggxnet.exe" (
  echo ggxnet.exe is missing next to this file.
  pause
  exit /b 1
)

echo This makes GasGuzzlers Extreme joins automatic:
echo   * the agent starts with Windows
echo   * it waits quietly on 127.0.0.1:3555
echo   * you click Join Game in Steam and it connects
echo.
echo No admin rights are needed - it is a per-user setting.
echo.

ggxnet.exe agent --install

echo.
echo Starting it now, so you do not have to log out.
start "" /min ggxnet.exe agent
echo.
echo Done. To undo later, run this folder's "Uninstall Agent.cmd".
pause
