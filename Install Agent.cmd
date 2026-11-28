@echo off
setlocal
cd /d "%~dp0"

if not exist "ggxnet.exe" (
  echo ggxnet.exe is missing next to this file.
  pause
  exit /b 1
)

rem The agent does not need the game itself, but it does need to know where Steam can
rem find the app. Ask once if this folder is not inside the install.
ggxnet.exe root >nul 2>&1
if errorlevel 1 (
  echo.
  echo Where is GasGuzzlers Extreme installed?
  echo Steam -^> right click the game -^> Manage -^> Browse local files
  echo.
  set /p GAMEDIR=Folder path: 
  ggxnet.exe root "%GAMEDIR%"
  if errorlevel 1 (
    echo.
    echo That folder was not recognised. Look for the one containing Bin64 .
    pause
    exit /b 1
  )
  echo.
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
