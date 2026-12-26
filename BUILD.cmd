@echo off
title Fidelity on Hustler - build
setlocal
set "HERE=%~dp0"
rem BUILD.cmd [processor]: znver5 (Ryzen 9000), znver4 (Ryzen 7000), x86-64-v3 (any with AVX2); without one, for the processor of this PC.
set "CPU=%~1"
if "%CPU%"=="" set "CPU=native"
where cargo >nul 2>&1
if errorlevel 1 (
  echo Rust is missing: get it from https://rustup.rs. It needs the C++ build tools of Visual Studio, too.
  pause
  exit /b 1
)
cd /d "%HERE%"
rem The first line of logs\play.log says this name.
set "HUSTLER_BUILD_ID=Fidelity on Hustler"
for /f "delims=" %%v in ('git describe --always --dirty 2^>nul') do set "HUSTLER_BUILD_ID=Fidelity on Hustler %%v"
set "RUSTFLAGS=-C target-cpu=%CPU%"
cargo build --release --locked -p hustler-game
if errorlevel 1 (
  echo It could not be built; the reason stands above.
  pause
  exit /b 1
)
if not exist bin mkdir bin
copy /y target\release\hustler_game.dll bin\hustler_game.dll >nul || goto held
copy /y target\release\hustler.exe bin\hustler_builder.exe >nul || goto held
rem The launcher is for any processor: it says so if this one cannot play. Without it there are SETUP.cmd and START.cmd.
set "RUSTFLAGS="
cargo build --release --locked --manifest-path launcher\Cargo.toml --target-dir target\launcher
if errorlevel 1 (
  echo The launcher could not be built; the reason stands above. The game is built: SETUP.cmd comes next, or START.cmd if that was done before.
  pause
  exit /b 1
)
copy /y target\launcher\release\Fidelity-Enhance.exe Fidelity-Enhance.exe >nul || goto held
echo Built: "%HUSTLER_BUILD_ID%" for "%CPU%". Fidelity-Enhance.exe is the launcher; SETUP.cmd and START.cmd do without it.
pause
exit /b 0

:held
echo The new files could not be put in place. Is the game or the launcher still running?
pause
exit /b 1
