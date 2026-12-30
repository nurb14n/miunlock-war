#!/data/data/com.termux/files/usr/bin/bash
# Jalankan Chromium GUI (Termux:X11) dengan remote debugging untuk
# menangkap request pembayaran via Mockara Gateway (QRIS charge).
# Jalankan dari sesi Termux BARU (jangan dari sesi yang menjalankan bot):
#   bash scripts/run-miunlock-chromium.sh
export DISPLAY=:1
termux-x11 :1 &
sleep 2
mkdir -p ~/.chromium-miunlock-profile
exec chromium-browser --remote-debugging-port=9222 --remote-debugging-address=127.0.0.1 --user-data-dir=$HOME/.chromium-miunlock-profile --no-first-run --no-default-browser-check https://partner.shopee.co.id/
