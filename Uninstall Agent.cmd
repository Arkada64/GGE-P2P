@echo off
setlocal
cd /d "%~dp0"

if not exist "ggxnet.exe" (
  echo ggxnet.exe is missing next to this file.
  pause
  exit /b 1
)

ggxnet.exe agent --uninstall
echo.
echo The agent will no longer start with Windows.
echo (Any agent still running will stop when you close it or restart.)
pause
