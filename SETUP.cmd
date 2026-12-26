@echo off
title Fidelity on Hustler - setup
setlocal
set "HERE=%~dp0"
echo Fidelity on Hustler - setup
echo.
rem This version's own: from its download, or built from this folder by BUILD.cmd.
set "MISSING=hustler_builder.exe"
if not exist "%HERE%bin\%MISSING%" goto unbuilt
set "MISSING=hustler_game.dll"
if not exist "%HERE%bin\%MISSING%" goto unbuilt
rem From CoinToss's release of Hustler.
set "MISSING=render.pack"
if not exist "%HERE%bin\%MISSING%" goto alone
set "MISSING=D3D12\D3D12Core.dll"
if not exist "%HERE%bin\%MISSING%" goto alone
if not exist "%HERE%game-dir.txt" goto ask
set /p "GAME="<"%HERE%game-dir.txt"
if not exist "%GAME%\game_scarlett_master.exe" goto ask
echo Game folder is already set to: %GAME%
choice /C YN /M "Use this game folder"
if errorlevel 2 goto ask
goto build

:ask
set "GAME="
set /p "GAME=Folder of your game (with game_scarlett_master.exe): "
if defined GAME set "GAME=%GAME:"=%"
if not exist "%GAME%\game_scarlett_master.exe" (
  echo There is no game_scarlett_master.exe in that folder.
  pause
  exit /b 1
)

:build
echo.
echo Making bin\hustler.exe from your copy of the game...
"%HERE%bin\hustler_builder.exe" pc-program "%GAME%\game_scarlett_master.exe" "%HERE%bin\hustler.exe" "d137"
if errorlevel 1 (
  echo bin\hustler.exe could not be made.
  pause
  exit /b 1
)
>"%HERE%game-dir.txt" echo %GAME%
echo Done. Starting the game...
call "%HERE%START.cmd"
exit /b

:unbuilt
if exist "%HERE%BUILD.cmd" (
  echo bin\%MISSING% is missing: start BUILD.cmd first. README.md has the steps, under "Building".
) else (
  echo bin\%MISSING% is missing: unpack the whole download again.
)
pause
exit /b 1

:alone
echo bin\%MISSING% is missing: it comes from the release of Hustler. README.md has the steps, under "Setup".
pause
exit /b 1
