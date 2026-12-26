@echo off
title Fidelity on Hustler - compile all pipelines
setlocal
rem Only this file's switches count, not what this window happens to have.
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
rem Compile every pipeline the engine is known to make (not only the ones drawn), on all threads of the processor, then exit before the title starts.
rem Fidelity's own programs are only among them once the game has been started: they are made from the player's game as it meets them.
set "LARP_PC_RENDER_COMPILE=%NUMBER_OF_PROCESSORS%"
rem game-derived data must stay outside the source tree (.larp-root)
if not exist "%LARP_DATA_DIR%" mkdir "%LARP_DATA_DIR%"
if not exist "%LARP_CACHE_DIR%" mkdir "%LARP_CACHE_DIR%"
if not exist "%HERE%logs" mkdir "%HERE%logs"
cd /d "%HERE%"
echo Compiling all pipelines on %NUMBER_OF_PROCESSORS% threads. That takes about ten minutes on eight cores.
echo Log: "%HERE%logs\compile.log"
"%HERE%bin\hustler.exe" > "%HERE%logs\compile.log" 2>&1
echo It ended with code %errorlevel%
pause
