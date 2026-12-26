@echo off
title Fidelity on Hustler
setlocal
rem Only these files' switches count, not what this window happens to have. env.ini beside this file has the player's own (docs\SWITCHES.md).
for /f "delims==" %%v in ('set LARP_ 2^>nul') do set "%%v="
set "HERE=%~dp0"
if not exist "%HERE%game-dir.txt" (
  echo Start SETUP.cmd first.
  pause
  exit /b 1
)
if not exist "%HERE%bin\render.pack" (
  echo bin\render.pack is missing, see README.md.
  pause
  exit /b 1
)
set /p LARP_GAME_DIR=<"%HERE%game-dir.txt"
set "LARP_DATA_DIR=%LOCALAPPDATA%\Hustler\data"
set "LARP_CACHE_DIR=%LOCALAPPDATA%\Hustler\cache"
set "LARP_DSTORAGE_CACHE_GB=15"
rem Everything else is set in F10 / settings.ini, or in env.ini
rem game-derived data must stay outside the source tree (.larp-root)
if not exist "%LARP_DATA_DIR%" mkdir "%LARP_DATA_DIR%"
if not exist "%LARP_CACHE_DIR%" mkdir "%LARP_CACHE_DIR%"
if not exist "%HERE%logs" mkdir "%HERE%logs"
echo The first start prepares about 100,000 graphics programs. That can take a while.
cd /d "%HERE%"
"%HERE%bin\hustler.exe" -skipToIIS > "%HERE%logs\play.log" 2>&1
set "CODE=%errorlevel%"
echo The game ended with code %CODE%
if not "%CODE%"=="0" echo README.md says what that means, under "When something goes wrong".
pause
