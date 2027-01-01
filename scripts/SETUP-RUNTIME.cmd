@echo off
title FUNK 3 - Runtime Setup
cd /d "%~dp0"
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0bin\get-runtime.ps1" %*
echo.
pause
