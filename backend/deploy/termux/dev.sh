#!/usr/bin/env bash
# Jalankan miunlock-war + tunnel cloudflared untuk development di Termux.
#
# Pemakaian:
#   cp deploy/termux/env.example deploy/termux/dev.env
#   # isi TELOXIDE_TOKEN dan MIUNLOCK_WAR_SESSION_KEY
#   bash deploy/termux/dev.sh
#
# Ctrl-C menghentikan bot dan tunnel.
set -euo pipefail

cd "$(dirname "$0")/../.."

ENV_FILE="${ENV_FILE:-deploy/termux/dev.env}"
if [[ -f "$ENV_FILE" ]]; then
    set -a
    # shellcheck disable=SC1090
    source "$ENV_FILE"
    set +a
fi

: "${TELOXIDE_TOKEN:?TELOXIDE_TOKEN belum diisi (lihat deploy/termux/env.example)}"
: "${MIUNLOCK_WAR_SESSION_KEY:?MIUNLOCK_WAR_SESSION_KEY belum diisi (lihat deploy/termux/env.example)}"

export MIUNLOCK_WAR_CONFIG="${MIUNLOCK_WAR_CONFIG:-deploy/config.example.toml}"
export RUST_LOG="${RUST_LOG:-info}"

PUBLIC_HOST="${PUBLIC_HOST:-mi.mockara.my.id}"
CLOUDFLARED_CONFIG="${CLOUDFLARED_CONFIG:-deploy/termux/cloudflared.yml}"
TUNNEL_LOG="${TUNNEL_LOG:-${PREFIX:-/tmp}/tmp/miunlock-war-cloudflared.log}"
mkdir -p "$(dirname "$TUNNEL_LOG")"

command -v cloudflared >/dev/null || {
    echo "cloudflared tidak ditemukan (pkg install cloudflared)" >&2
    exit 1
}
[[ -f "$CLOUDFLARED_CONFIG" ]] || {
    echo "Buat $CLOUDFLARED_CONFIG dari cloudflared.yml.example" >&2
    exit 1
}

# Jaga perangkat tetap bangun selama war/tunnel berjalan.
command -v termux-wake-lock >/dev/null && termux-wake-lock || true

cloudflared tunnel --config "$CLOUDFLARED_CONFIG" run >"$TUNNEL_LOG" 2>&1 &
TUNNEL_PID=$!
trap 'kill "$TUNNEL_PID" 2>/dev/null || true' EXIT INT TERM

sleep 2
if ! kill -0 "$TUNNEL_PID" 2>/dev/null; then
    echo "cloudflared gagal berjalan; lihat $TUNNEL_LOG" >&2
    exit 1
fi

echo
echo

cargo run -p miunlock-war