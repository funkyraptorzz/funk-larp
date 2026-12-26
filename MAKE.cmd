@echo off
title Fidelity on Hustler - make the program
setlocal
set "HERE=%~dp0"
if not exist "%HERE%bin\hustler_builder.exe" (
  echo bin\hustler_builder.exe is missing: unpack the whole download again, or start BUILD.cmd if this is the source.
  pause
  exit /b 1
)
set "GAME="
set /p "GAME=Folder of your game (with game_scarlett_master.exe): "
if defined GAME set "GAME=%GAME:"=%"
if not exist "%GAME%\game_scarlett_master.exe" (
  echo There is no game_scarlett_master.exe in that folder.
  pause
  exit /b 1
)
"%HERE%bin\hustler_builder.exe" pc-program "%GAME%\game_scarlett_master.exe" "%HERE%bin\hustler.exe" "d137"
if errorlevel 1 (
  pause
  exit /b 1
)
>"%HERE%game-dir.txt" echo %GAME%
echo Done. START.cmd starts the game.
pause
