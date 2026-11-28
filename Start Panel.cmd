@echo off
setlocal
cd /d "%~dp0"

if not exist "ggxnet.exe" (
  if not exist "target\release\ggxnet.exe" (
    echo Building ggxnet...
    cargo build --release --offline || goto :failed
  )
  copy /Y "target\release\ggxnet.exe" "ggxnet.exe" >nul
)

echo Starting GGXNet panel at http://127.0.0.1:8099/
ggxnet.exe panel --root "%~dp0.." --port 8099
goto :eof

:failed
echo.
echo Build failed. Install Rust from https://rustup.rs and run this file again.
pause
