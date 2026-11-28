@echo off
setlocal
cd /d "%~dp0"

if not exist "ggxnet.exe" (
  echo ggxnet.exe not found. Build it first:
  echo   cargo build --release --offline
  echo   copy target\release\ggxnet.exe ggxnet.exe
  pause
  exit /b 1
)

set "OUT=dist\GGE-P2P-Joiner"

if exist dist rmdir /s /q dist
mkdir "%OUT%" || goto :failed

copy /Y "ggxnet.exe" "%OUT%\" >nul || goto :failed
if exist "xinput9_1_0.dll" copy /Y "xinput9_1_0.dll" "%OUT%\" >nul
copy /Y "Join a game.cmd"   "%OUT%\" >nul || goto :failed
copy /Y "Install Agent.cmd"   "%OUT%\" >nul || goto :failed
copy /Y "Uninstall Agent.cmd" "%OUT%\" >nul || goto :failed
copy /Y "JOINING.md" "%OUT%\README.md" >nul || goto :failed

if exist "native\steam_api64.dll" (
  mkdir "%OUT%\native" 2>nul
  copy /Y "native\steam_api64.dll" "%OUT%\native\" >nul
  echo Included native\steam_api64.dll
) else (
  echo No native DLL bundled - the joiner will fall back to the game's own copy.
)

tar -a -c -f "dist\GGE-P2P-Joiner.zip" -C dist GGE-P2P-Joiner || goto :failed

echo.
echo Wrote dist\GGE-P2P-Joiner.zip
echo Send that zip to whoever is joining.
pause
goto :eof

:failed
echo.
echo Packaging failed.
pause
exit /b 1
