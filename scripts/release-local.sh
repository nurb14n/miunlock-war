#!/usr/bin/env bash
# Rilis APK lokal di Termux (pengganti CI release): hitung versi dari rilis
# GitHub terakhir, build release bertanda tangan keystore lokal, verifikasi
# fingerprint, terbitkan GitHub Release via gh CLI, lalu bersihkan rilis +
# tag lama (sisakan 3 terbaru) beserta artifact Actions yang lebih tua.
#
# Tag rilis memakai namespace `android/vX.Y.Z` agar konsisten dengan
# .github/workflows/android.yml. Rilis rolling `android-latest` tidak disentuh.
#
# Prasyarat:
#   - signing.env berisi ANDROID_KEYSTORE_PASSWORD, ANDROID_KEY_ALIAS,
#     ANDROID_KEY_PASSWORD (atau nama RELEASE_* yang dipetakan otomatis) dan
#     keystore release.p12 / release.jks / release.keystore di direktori rahasia.
#     Default: ~/.miunlock-war-secrets (bisa diatur MIWAR_SECRETS_DIR).
#   - ANDROID_HOME (default ~/android-sdk) berisi platform & build-tools.
#   - gh CLI terautentikasi dan origin menunjuk repo GitHub yang benar.
#
# Pakai: bash scripts/release-local.sh [--full|--cleanup-only]
#   Default hanya assembleRelease (test + lint diasumsikan sudah dijalankan
#   saat development). --full menjalankan testDebugUnitTest + lintDebug juga.
#   --cleanup-only hanya menjalankan pembersihan rilis/artifacts lama.
#   Build dibatasi --max-workers=1 dan daemon dimatikan selesai build agar
#   tidak menekan RAM perangkat saat production berjalan.
#
# Output terminal dibuat ringkas: hanya banner langkah, hasil OK,
# warning/error (dengan isi log seperlunya). Output mentah perintah berat
# (Gradle/gh) ditangkap ke berkas log sementara dan hanya ditampilkan
# bila perintah itu gagal.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

# Repo GitHub tujuan rilis. gh tanpa -R bisa memilih remote yang salah
# (mis. upstream) bila repo punya beberapa remote. Default dari origin.
REPO="${MIWAR_GH_REPO:-}"
if [ -z "$REPO" ]; then
  REPO=$(git config --get remote.origin.url 2>/dev/null \
    | sed -E 's#(git@|ssh://git@|https://|http://)github\.com[:/]##; s#\.git$##' || true)
fi
if ! printf '%s' "$REPO" | grep -Eq '^[^/]+/[^/]+$'; then
  fatal "repo GitHub tidak bisa ditentukan dari remote origin; set MIWAR_GH_REPO=owner/name"
fi

# --- Pembantu tampilan -------------------------------------------------------
# Warna hanya bila stdout/stderr benar-benar terminal (aman untuk pipe/log).
if [ -t 1 ]; then
  C_BOLD=$'\033[1m'; C_GREEN=$'\033[32m'; C_YELLOW=$'\033[33m'; C_RED=$'\033[31m'; C_RESET=$'\033[0m'
else
  C_BOLD=""; C_GREEN=""; C_YELLOW=""; C_RED=""; C_RESET=""
fi

step() { # step "teks langkah"
  printf '\n%s== %s ==%s\n' "$C_BOLD" "$*" "$C_RESET"
}
ok() { # ok "pesan singkat"
  printf '  %sOK%s  %s\n' "$C_GREEN" "$C_RESET" "$*"
}
warn() { # warn "pesan" (ke stderr)
  printf '%sWARN:%s %s\n' "$C_YELLOW" "$C_RESET" "$*" >&2
}
fatal() { # fatal "pesan" - selalu keluar 1
  printf '%sFATAL:%s %s\n' "$C_RED" "$C_RESET" "$*" >&2
  exit 1
}
note() { # note "info penting non-error"
  printf '  %s\n' "$*"
}

# Berkas log sementara untuk output perintah berat; dibersihkan di trap.
LOG_DIR="$(mktemp -d)"
trap 'rm -rf "$LOG_DIR"' EXIT

# Jalankan perintah dengan output ditangkap. Sukses: hanya ringkasan
# dilempar pemanggil. Gagal: seluruh log dicetak ke stderr lalu status
# asli diteruskan. $1 = label kegagalan.
run_capture() {
  local label="$1"; shift
  local log="$LOG_DIR/capture.log"
  local rc=0
  "$@" >"$log" 2>&1 || rc=$?
  [ "$rc" -eq 0 ] && return 0
  printf '%s%s gagal - output perintah:%s\n' "$C_RED" "$label" "$C_RESET" >&2
  sed 's/^/    /' "$log" >&2
  return "$rc"
}

# Daftar rilis android/v* terbaru sebagai baris "tagName<TAB>createdAt".
android_releases() {
  gh release list -R "$REPO" -L 100 --json tagName,createdAt \
    -q '.[] | select(.tagName|startswith("android/v")) | [.tagName,.createdAt] | @tsv' \
    2>/dev/null || true
}

cleanup_old_releases() {
  step "Cleanup rilis lama (pertahankan 3 terbaru)"
  if ! gh repo view "$REPO" --json nameWithOwner -q .nameWithOwner >/dev/null 2>"$LOG_DIR/gh.err"; then
    warn "tidak bisa membaca repo $REPO via gh: $(head -1 "$LOG_DIR/gh.err")"
    return 1
  fi
  local -a lines=()
  mapfile -t lines < <(android_releases)
  local deleted_releases=0
  if [ "${#lines[@]}" -gt 3 ]; then
    local line old
    for line in "${lines[@]:3}"; do
      old="${line%%$'\t'*}"
      if gh release delete "$old" -R "$REPO" --cleanup-tag --yes >"$LOG_DIR/gh.log" 2>&1; then
        deleted_releases=$((deleted_releases + 1))
      else
        warn "gagal menghapus rilis $old: $(head -1 "$LOG_DIR/gh.log")"
      fi
    done
  fi
  local cutoff=""
  if [ "${#lines[@]}" -ge 3 ]; then
    cutoff="${lines[2]#*$'\t'}"
  fi
  local deleted_artifacts=0 kept_artifacts=0
  if [ -n "$cutoff" ]; then
    # Python hanya mencetak baris ringkasan ke stdout (satu baris
    # "DELETED=<n> KEPT=<n>"); kegagalan API masuk stderr sebagai WARN.
    local summary
    if summary=$(python3 - "$REPO" "$cutoff" 2>"$LOG_DIR/artifacts.err" <<'PYEOF'
import json, subprocess, sys
repo, cutoff = sys.argv[1], sys.argv[2]
def gh_api(*args):
    r = subprocess.run(["gh", "api", *args], capture_output=True, text=True)
    if r.returncode != 0:
        print("WARN gh api gagal:", args[0], r.stderr.strip()[:200], file=sys.stderr)
        return None
    return json.loads(r.stdout) if r.stdout.strip() else {}
# Kumpulkan semua artifact dulu sebelum menghapus. Menghapus sambil
# paging maju menggeser item halaman berikutnya sehingga sebagian
# terlewat. Hitung deleted hanya bila DELETE benar-benar sukses.
stale = []
kept = 0
page = 1
while True:
    d = gh_api(f"repos/{repo}/actions/artifacts?page={page}&per_page=100")
    if d is None:
        break
    arts = d.get("artifacts", [])
    if not arts:
        break
    for a in arts:
        if a.get("created_at", "") < cutoff:
            stale.append(a["id"])
        else:
            kept += 1
    if len(arts) < 100:
        break
    page += 1
deleted = 0
for aid in stale:
    if gh_api("-X", "DELETE", f"repos/{repo}/actions/artifacts/{aid}") is not None:
        deleted += 1
print(f"DELETED={deleted} KEPT={kept}")
PYEOF
    ); then
      # Teruskan warning dari python (stderr) apa adanya.
      [ -s "$LOG_DIR/artifacts.err" ] && cat "$LOG_DIR/artifacts.err" >&2
      deleted_artifacts=$(printf '%s' "$summary" | sed -n 's/.*DELETED=\([0-9]*\).*/\1/p')
      kept_artifacts=$(printf '%s' "$summary" | sed -n 's/.*KEPT=\([0-9]*\).*/\1/p')
    else
      warn "pembersihan artifact gagal: $(head -1 "$LOG_DIR/artifacts.err")"
    fi
  fi
  ok "rilis dihapus: $deleted_releases, artifact dihapus: ${deleted_artifacts:-0} (dipertahankan: ${kept_artifacts:-0})"
}

FULL=0
CLEANUP_ONLY=0
case "${1:-}" in
  --full) FULL=1 ;;
  --cleanup-only) CLEANUP_ONLY=1 ;;
esac
if [ "$CLEANUP_ONLY" = "1" ]; then
  cleanup_old_releases
  exit 0
fi

step "Prasyarat & versi"
SECRETS_DIR="${MIWAR_SECRETS_DIR:-$HOME/.miunlock-war-secrets}"
SIGNING_ENV="$SECRETS_DIR/signing.env"
KEYSTORE="${ANDROID_KEYSTORE_PATH:-}"
if [ -z "$KEYSTORE" ]; then
  for candidate in release.p12 release.jks release.keystore; do
    if [ -s "$SECRETS_DIR/$candidate" ]; then
      KEYSTORE="$SECRETS_DIR/$candidate"
      break
    fi
  done
fi
[ -n "$KEYSTORE" ] && [ -s "$KEYSTORE" ] || fatal "keystore tidak ditemukan (set ANDROID_KEYSTORE_PATH atau taruh release.p12/.jks di $SECRETS_DIR)"
[ -s "$SIGNING_ENV" ] || fatal "file wajib tidak ada/kosong: $SIGNING_ENV"
ok "berkas wajib tersedia"
ok "keystore: $KEYSTORE"

# --- Versi berikutnya dari rilis GitHub terakhir (fallback git tag) ---
# Satu sumber kebenaran: run number. versionName = digit run:
# run/100 . (run/10)%10 . run%10. Jadi naik satu run otomatis rollover
# 9 -> 0 ke grup atas: v0.3.9 (run 39) -> v0.4.0 (run 40).
# Tag TIDAK dihitung aritmetika per komponen.
BASE_TAG="android/v0.3.0"   # versi default android/app/build.gradle.kts saat belum ada rilis
PREV_TAG=$(android_releases | head -1 | cut -f1)
if [ -z "$PREV_TAG" ]; then
  PREV_TAG=$(git tag --list 'android/v*' --sort=-v:refname | head -1)
fi
if [ -z "$PREV_TAG" ]; then
  PREV_TAG="$BASE_TAG"
  note "belum ada rilis Android sebelumnya; basis versi $BASE_TAG"
fi
VER="${PREV_TAG#android/v}"
if ! echo "$VER" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$'; then
  fatal "tag sebelumnya tidak valid: '$PREV_TAG'"
fi
IFS=. read -r A B C <<EOF
$VER
EOF
if [ "$A" -gt 9 ] || [ "$B" -gt 9 ] || [ "$C" -gt 9 ]; then
  fatal "komponen versi harus satu digit agar run number konsisten: $PREV_TAG"
fi
RUN=$((A * 100 + B * 10 + C + 1))
VERSION="$((RUN / 100)).$(((RUN / 10) % 10)).$((RUN % 10))"
TAG="android/v$VERSION"
if gh release view "$TAG" -R "$REPO" >/dev/null 2>&1; then
  fatal "rilis $TAG sudah ada di GitHub"
fi
# Pastikan tag sebelumnya ada lokal (rilis via gh tidak otomatis ada di
# clone lokal) agar git log untuk catatan rilis tidak gagal.
if ! git rev-parse -q --verify "refs/tags/${PREV_TAG}" >/dev/null; then
  git fetch -q origin "refs/tags/${PREV_TAG}:refs/tags/${PREV_TAG}" 2>/dev/null || true
fi
printf '  Berikutnya : %s (dari %s, run %s)%s\n' "$TAG" "$PREV_TAG" "$RUN" "$( [ "$FULL" = "1" ] && echo '  [mode --full: test + lint]' )"

if [ -n "$(git status --porcelain)" ]; then
  warn "working tree tidak bersih; APK dibangun dari kode lokal apa adanya"
fi
UPSTREAM=$(git rev-parse --abbrev-ref --symbolic-full-name '@{u}' 2>/dev/null || true)
if [ -n "$UPSTREAM" ] && [ "$(git rev-parse HEAD)" != "$(git rev-parse "$UPSTREAM")" ]; then
  warn "HEAD lokal berbeda dari $UPSTREAM; tag rilis dibuat gh di HEAD remote - push dulu bila perlu"
fi

# --- Lingkungan build --------------------------------------------------------
set -a
# shellcheck disable=SC1090
. "$SIGNING_ENV"
set +a
ANDROID_KEYSTORE_PASSWORD="${ANDROID_KEYSTORE_PASSWORD:-${RELEASE_STORE_PASSWORD:-}}"
ANDROID_KEY_ALIAS="${ANDROID_KEY_ALIAS:-${RELEASE_KEY_ALIAS:-}}"
ANDROID_KEY_PASSWORD="${ANDROID_KEY_PASSWORD:-${RELEASE_KEY_PASSWORD:-}}"
[ -n "$ANDROID_KEYSTORE_PASSWORD" ] || fatal "password keystore kosong (ANDROID_KEYSTORE_PASSWORD / RELEASE_STORE_PASSWORD)"
[ -n "$ANDROID_KEY_ALIAS" ] || fatal "alias key kosong (ANDROID_KEY_ALIAS / RELEASE_KEY_ALIAS)"
export ANDROID_KEYSTORE_PATH="$KEYSTORE"
export ANDROID_KEYSTORE_PASSWORD ANDROID_KEY_ALIAS ANDROID_KEY_PASSWORD
export ANDROID_VERSION_CODE="$RUN"
export ANDROID_VERSION_NAME="$VERSION"
export ANDROID_HOME="${ANDROID_HOME:-$HOME/android-sdk}"

BUILD_TOOLS=""
if [ -d "$ANDROID_HOME/build-tools" ]; then
  BUILD_TOOLS=$(ls "$ANDROID_HOME/build-tools" | sort -V | tail -1)
fi
APKSIGNER=""
if [ -n "$BUILD_TOOLS" ] && [ -x "$ANDROID_HOME/build-tools/$BUILD_TOOLS/apksigner" ]; then
  APKSIGNER="$ANDROID_HOME/build-tools/$BUILD_TOOLS/apksigner"
elif command -v apksigner >/dev/null; then
  APKSIGNER=$(command -v apksigner)
fi
KEYTOOL=""
if command -v keytool >/dev/null; then
  KEYTOOL=$(command -v keytool)
fi

# --- Precheck keystore fail-fast (password key harus bisa membaca key) ---
if command -v jshell >/dev/null; then
  if ! KEYSTORE_PATH="$KEYSTORE" jshell -s - <<'JS' 2>/dev/null | grep -q KEY-READ-OK
import java.security.KeyStore;
var ks=KeyStore.getInstance("PKCS12");
try { ks.load(new java.io.FileInputStream(System.getenv("KEYSTORE_PATH")), System.getenv("ANDROID_KEYSTORE_PASSWORD").toCharArray()); } catch (Exception e) { ks=KeyStore.getInstance("JKS"); ks.load(new java.io.FileInputStream(System.getenv("KEYSTORE_PATH")), System.getenv("ANDROID_KEYSTORE_PASSWORD").toCharArray()); }
var k=ks.getKey(System.getenv("ANDROID_KEY_ALIAS"), System.getenv("ANDROID_KEY_PASSWORD").toCharArray());
System.out.println(k!=null?"KEY-READ-OK":"KEY-NULL");
/exit
JS
  then
    fatal "keystore gagal dibaca (password/alias salah?)"
  fi
  ok "keystore dapat dibaca"
else
  note "jshell tidak tersedia; precheck keystore dilewati"
fi

run_gradle() {
  # Aapt2 Termux (aapt2FromMavenOverride) memuntahkan error semu
  # "No package ID 7f found..." dari daemon-nya; build tetap hijau.
  # Baris itu disaring dari log yang disimpan/ditampilkan. pipefail
  # tetap membuat kegagalan Gradle fatal lewat status check di bawah.
  local desc="$1"; shift
  step "$desc"
  local raw="$LOG_DIR/gradle.raw.log" log="$LOG_DIR/gradle.log"
  local rc=0
  android/gradlew -p android "$@" --no-daemon --console=plain --max-workers=1 >"$raw" 2>&1 || rc=$?
  if [ "$rc" -eq 0 ]; then
    grep -v -e "No package ID 7f found for resource ID" \
      -e "Unable to set daemon's environment variables" "$raw" >"$log" || true
    local build_line
    build_line=$(grep -E "^BUILD (SUCCESSFUL|FAILED)" "$log" | tail -1 || true)
    [ -n "$build_line" ] && ok "$build_line"
    local warn_count
    warn_count=$(grep -ciE "warning" "$log" || true)
    if [ "${warn_count:-0}" -gt 0 ]; then
      warn "$warn_count baris mengandung 'warning' - 20 pertama:"
      grep -iE "warning" "$log" | head -20 | sed 's/^/    /' >&2 || true
    fi
    return 0
  fi
  grep -v "No package ID 7f found for resource ID" "$raw" >"$log" || true
  printf '%s%s gagal - 80 baris terakhir log:%s\n' "$C_RED" "$desc" "$C_RESET" >&2
  tail -n 80 "$log" | sed 's/^/    /' >&2
  return "$rc"
}

# Daemon dimatikan di akhir agar RAM tidak tertahan.
cleanup_gradle() { android/gradlew -p android --stop >/dev/null 2>&1 || true; }
trap 'cleanup_gradle; rm -rf "$LOG_DIR"' EXIT

START=$(date +%s)
if [ "$FULL" = "1" ]; then
  if ! run_gradle "Build release + test + lint (--full)" :app:testDebugUnitTest :app:lintDebug :app:assembleRelease; then
    fatal "build --full gagal (log di atas)"
  fi
else
  if ! run_gradle "Build release (assembleRelease)" :app:assembleRelease; then
    fatal "build release gagal (log di atas)"
  fi
fi
BUILD_SECONDS=$(( $(date +%s) - START ))

# --- Verifikasi signature + staging aset ---
step "Verifikasi signature & staging aset"
APK=android/app/build/outputs/apk/release/app-release.apk
[ -s "$APK" ] || fatal "APK tidak ditemukan: $APK"
[ -n "$APKSIGNER" ] || fatal "apksigner tidak ditemukan (build-tools atau PATH)"
[ -n "$KEYTOOL" ] || fatal "keytool tidak ditemukan"
if ! "$APKSIGNER" verify --print-certs "$APK" > "$LOG_DIR/certs.txt" 2>"$LOG_DIR/apksigner.err"; then
  cat "$LOG_DIR/apksigner.err" >&2
  fatal "apksigner verify gagal untuk $APK"
fi
SIGN_SHA1=$(awk '/SHA-1 digest:/{print $NF}' "$LOG_DIR/certs.txt" | tr -d ':' | tr 'A-F' 'a-f')
KEY_SHA1=$("$KEYTOOL" -list -v -keystore "$KEYSTORE" -storepass "$ANDROID_KEYSTORE_PASSWORD" 2>/dev/null | awk '/SHA1:/{print $2}' | tr -d ':' | tr 'A-F' 'a-f')
if [ -z "$SIGN_SHA1" ] || [ -z "$KEY_SHA1" ]; then
  fatal "SHA-1 tidak terbaca (apk='${SIGN_SHA1:-kosong}' keystore='${KEY_SHA1:-kosong}')"
fi
if [ "$SIGN_SHA1" != "$KEY_SHA1" ]; then
  fatal "fingerprint APK tidak cocok dengan keystore"
fi
ok "fingerprint cocok dengan keystore"

rm -rf dist-release
mkdir -p dist-release
APK_NAME="miunlock-war_v${VERSION}.apk"
cp "$APK" "dist-release/$APK_NAME"
(cd dist-release && sha256sum "$APK_NAME" | awk '{print $1}' > "$APK_NAME.sha256")
APK_SIZE=$(stat -c%s "dist-release/$APK_NAME")
APK_SHA256=$(awk '{print $1}' "dist-release/$APK_NAME.sha256")
ok "aset disiapkan: $APK_NAME ($(numfmt --to=iec "$APK_SIZE" 2>/dev/null || echo "$APK_SIZE byte")), sha256 ${APK_SHA256:0:16}..."

# --- Terbitkan GitHub Release ---
step "Terbitkan GitHub Release $TAG"
NOTES_FILE=$(mktemp)
{
  echo "Rilis Android Miunlock War v$VERSION (versionCode $RUN)."
  echo
  echo "Perubahan sejak $PREV_TAG:"
  (git log --oneline "${PREV_TAG}..HEAD" -- android 2>/dev/null || git log --oneline -20 -- android) | sed 's/^/- /' | head -60
} > "$NOTES_FILE"
if ! run_capture "gh release create $TAG" \
    gh release create "$TAG" -R "$REPO" "dist-release/$APK_NAME" "dist-release/$APK_NAME.sha256" \
    --title "Miunlock War Android v$VERSION" --notes-file "$NOTES_FILE"; then
  rm -f "$NOTES_FILE"
  fatal "gh release create gagal (output perintah di atas)"
fi
rm -f "$NOTES_FILE"
rm -rf dist-release
ok "rilis terbit"

# --- Bersihkan rilis/tag/artifact lama (non-fatal bila gagal) ---
cleanup_old_releases || warn "cleanup rilis lama gagal (non-fatal, rilis tetap terbit)"

RELEASE_URL=$(gh release view "$TAG" -R "$REPO" --json url -q .url 2>/dev/null || true)

step "Selesai"
printf '  Rilis       : %s (dari %s, run %s)\n' "$TAG" "$PREV_TAG" "$RUN"
printf '  APK         : %s (%s)\n' "$APK_NAME" "$(numfmt --to=iec "$APK_SIZE" 2>/dev/null || echo "$APK_SIZE byte")"
printf '  SHA-256     : %s\n' "$APK_SHA256"
printf '  Build       : %ss\n' "$BUILD_SECONDS"
[ -n "$RELEASE_URL" ] && printf '  URL         : %s\n' "$RELEASE_URL"
printf '\n%sRilis %s selesai.%s\n' "$C_BOLD" "$TAG" "$C_RESET"
