#!/usr/bin/env bash
cd "$(dirname "$0")" || exit 1
echo "Dialogue Clean başlatılıyor..."
echo "Tarayıcı: http://127.0.0.1:8787"
if command -v open >/dev/null 2>&1; then open http://127.0.0.1:8787; elif command -v xdg-open >/dev/null 2>&1; then xdg-open http://127.0.0.1:8787; fi
exec node server.mjs
