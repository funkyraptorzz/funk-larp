@echo off
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0bin\launch-funk.ps1" -Resolution 1280x720 %*
if errorlevel 1 pause
