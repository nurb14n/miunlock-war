# AGENTS.md

## Repo shape
- Dua bagian utama: `android/` (APK Android Kotlin) dan `backend/` (server Rust). Workspace Rust ada di `backend/` (`Cargo.toml`, `resolver = "3"`, edition 2024) dengan crate di `backend/crates/`: `micommunity` (client/parser API Mi Community), `migate` (auth Xiaomi + session store terenkripsi), `miunlock-war-core` (domain murni), `miunlock-war` (binary + config).
- Paket Python lama (`miapply/`, `micommunity/` di root) sudah dihapus; yang aktif hanya crate Rust di `backend/crates/`.
- `origin` adalah fork `nurb14n/miunlock-war`; `upstream` adalah `MiForge/MiCommunityTool`. Push ke `origin`, jangan ke `upstream`.
- `android/` adalah APK client "Miunlock War" (Kotlin + Jetpack Compose Material 3) untuk login akun Mi langsung di perangkat, login akun klien (email/password), dan mengirim sesi + service token ke server lewat API bearer token.

## Commands
- `just check` = `cargo fmt --all --check` -> `cargo clippy --workspace --all-targets -- -D warnings` -> `cargo test --workspace`. Jalankan sebelum menyelesaikan perubahan.
- Satu test: `cargo test -p miunlock-war-core offset::tests::quota_after_midnight_sends_earlier`
- Cek satu crate: `cargo check -p micommunity`
- Lihat config hasil parse: `MIUNLOCK_WAR_CONFIG=deploy/config.example.toml cargo run -p miunlock-war`
- Build APK: `ANDROID_HOME=$HOME/android-sdk android/gradlew -p android :app:assembleDebug` (SDK platform 37, build-tools 36.0.0, AGP 9.5.3).
- Menjalankan bot butuh `TELOXIDE_TOKEN`, `MIUNLOCK_WAR_SESSION_KEY` (base64 32 byte), dan `MIUNLOCK_WAR_CONFIG`.
- Termux tidak punya rustup, jadi `rust-toolchain.toml` tidak berpengaruh di device ini.

## Conventions
- MSRV 1.85 (edition 2024). Jangan memakai fitur di atas MSRV walau toolchain lokal lebih baru.
- Dependency dipusatkan di `[workspace.dependencies]` root; setiap crate mewarisi `[lints] workspace = true`.
- `miunlock-war-core` harus tetap murni: tanpa I/O, async, atau DB; waktu dalam epoch milidetik.
- `migate::XiaomiAuth` membawa cookie jar sendiri: satu instance per akun, jangan dipakai bersama. Sesi disimpan AES-256-GCM lewat `SessionStore` (file `0600`, format `[versi][nonce][ciphertext]`).
- Error memakai `thiserror` di library; `anyhow` hanya di binary `miunlock-war`.
- Default config ada di `crates/miunlock-war/src/config.rs`; `deploy/config.example.toml` harus identik dengan default (ada test yang menegakkannya).
- Parser `micommunity` menerima `serde_json::Value` dan diuji tanpa jaringan; jangan menambah I/O ke parser.
- Semantik offset: negatif = kirim lebih awal. Aturan adaptif ada di `miunlock-war-core::offset`.
- Format sesi `[versi=1][nonce 12][AES-GCM]` dan KDF (`miwar-pair:v1:` + kode pairing / bearer token ternormalisasi, SHA-256) harus identik antara `migate::SessionCipher`/`miunlock-war::pairing` dan `android/.../Session.kt`. Ubah keduanya bersamaan. APK mengirim `LoginBundle` (sesi + service token); server menyimpannya sebagai `{account_id}.session` dan `{account_id}.service`.
- Proxy per akun disimpan di `mi_accounts.proxy_url` dan dipakai lewat `miunlock-war::http::build_client`; satu akun harus memakai proxy yang sama terus-menerus, jangan rotasi.
- War engine ada di `miunlock-war::war`: `scheduler` menahan credit saat `/war <label>` lalu spawn task, `runner` menghitung waktu kirim dari NTP + `Instant` + RTT TCP. Aritmetika GMT+8 murni ada di `miunlock-war-core::time` (offset tetap, tanpa DST).
- Task war hanya hidup di memori: restart proses meninggalkan `war_runs` berstatus `reserved/sent/unknown` dan credit tertahan sampai rekonsiliasi dibuat. Jangan menganggap war otomatis lanjut setelah restart.
- SQLite: WAL, foreign key, busy timeout 5 dtk. Satu instance bot per database.
- Pembayaran via Mockara Gateway (proxy Midtrans Core API QRIS): crate `mockara` (client) + `miunlock-war::payments` (endpoint `/v1/pay/mockara`, poller 15 dtk). Charge lewat `POST /v1/qris/charges`, korelasi transaksi lewat `order_id` (format `mw-<invoice_id>`), status sinkron lewat `GET /v1/transactions/{order_id}?sync=true`. Kredensial: env `MOCKARA_API_KEY` + `MOCKARA_BASE_URL`.
- Artefak deploy ada di `backend/deploy/` (systemd, env contoh, Caddyfile, README).
- Tidak ada `.unwrap()` di jalur produksi.
