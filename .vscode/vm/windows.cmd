@echo off
rem Builds and runs DMX Tester on the Windows VM. Called by run.sh from the Mac.
setlocal
cd /d "%~dp0..\.."

rem A running copy from a previous launch would lock the executable.
taskkill /IM dmx-tester.exe /F >nul 2>&1

echo ==^> Building the front end
cd gui
call npm install --no-audit --no-fund || exit /b 1
call npm run build || exit /b 1
cd ..

if "%~1"=="release" (set "flags=--release" & set "profile=release") else (set "flags=" & set "profile=debug")
echo ==^> Building the app (%profile%)
cargo build -p dmx-tester --features tauri/custom-protocol %flags% || exit /b 1

if defined CARGO_TARGET_DIR (set "target=%CARGO_TARGET_DIR%") else (set "target=%CD%\target")
echo ==^> Running
"%target%\%profile%\dmx-tester.exe"
