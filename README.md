# Miunlock War

Aplikasi Android + backend Rust untuk mengikuti "war" permohonan unlock bootloader Xiaomi di Mi Community: login akun Mi di perangkat, kirim sesi ke server, lalu jadwalkan permohonan tepat saat kuota harian reset (00:00 GMT+8 / 23:00 WIB).

Repo ini adalah rewrite aktif dari [MiCommunityTool](https://github.com/MiForge/MiCommunityTool) (upstream); paket Python lama disimpan sebagai referensi.

## Komponen

- **`android/`** - APK Android "Miunlock War" (Kotlin + Jetpack Compose Material 3):
  login akun Mi (captcha + verifikasi 2FA), login akun klien, kirim sesi + service token ke server, dashboard credit, dan penjadwalan war.
- **`backend/`** - server Rust (workspace di `backend/`):
  - `miunlock-war` - binary bot Telegram admin, API klien, war engine (scheduler + runner timing NTP/RTT), pembayaran Midtrans.
  - `miunlock-war-core` - domain murni: status war, credit, offset adaptif, aritmetika waktu GMT+8.
  - `micommunity` - client/parser API Mi Community.
  - `migate` - auth Xiaomi dan penyimpanan sesi terenkripsi.
- **`scripts/`** - `release-local.sh` untuk build dan menerbitkan APK release ke GitHub Releases.
- **`miapply/`**, **`micommunity/`** - paket Python lama, dipertahankan sebagai referensi:
  [CLI](./miapply/README.md) · [library](./micommunity/README.md).

## Build & jalankan

### Backend

Butuh Rust 1.85+ (edition 2024). Dari root repo:

```bash
just check            # fmt + clippy -D warnings + test workspace
cargo run --manifest-path backend/Cargo.toml -p miunlock-war --
```

Variabel lingkungan wajib: `TELOXIDE_TOKEN`, `MIUNLOCK_WAR_SESSION_KEY` (base64 32 byte), dan `MIUNLOCK_WAR_CONFIG` (opsional, default dari `backend/crates/miunlock-war/src/config.rs`).

Panduan deploy ada di [`backend/deploy/README.md`](backend/deploy/README.md) (VPS + systemd + Caddy),
development Termux di [`backend/deploy/termux/README.md`](backend/deploy/termux/README.md).

### APK

```bash
ANDROID_HOME=$HOME/android-sdk android/gradlew -p android :app:assembleDebug
```

Untuk release bertanda tangan yang langsung diterbitkan ke GitHub:

```bash
bash scripts/release-local.sh          # assembleRelease + GitHub Release
bash scripts/release-local.sh --full   # + testDebugUnitTest + lintDebug
```

Script membaca keystore dan password dari `~/.miunlock-war-secrets`
(`release.p12` + `signing.env`), membuat tag `android/vX.Y.Z`, dan menyimpan APK + SHA-256
di GitHub Releases. Workflow CI Android ada di [`.github/workflows/android.yml`](.github/workflows/android.yml).

## Lisensi

MIT - lihat [LICENSE](./LICENSE).
