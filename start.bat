@echo off
cd /d "%~dp0"
echo Dialogue Clean baslatiliyor...
echo Tarayici: http://127.0.0.1:8787
start "" http://127.0.0.1:8787
where node >nul 2>&1 && node server.mjs || "C:\Program Files\nodejs\node.exe" server.mjs
pause
