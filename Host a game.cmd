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

rem First run: remember where the game is, so this works from any folder.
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

echo Starting GGXNet panel at http://127.0.0.1:8099/
ggxnet.exe panel --port 8099
goto :eof

:failed
echo.
echo Build failed. Install Rust from https://rustup.rs and run this file again.
pause
