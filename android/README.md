# Miunlock War (APK)

Aplikasi Android klien **Miunlock War** (Kotlin + Jetpack Compose Material 3).
APK login ke akun Mi langsung di HP, mengambil sesi (`userId`, `passToken`,
`deviceId`) dan service token, mengirimkannya ke server Miunlock War secara
terenkripsi, lalu menampilkan saldo credit dan menjadwalkan war.

Bot Telegram hanya dipakai admin (`/clientinfo`, `/grantclient`, `/warclient`).

## Alur

1. Daftar/login akun klien dengan email dan password di APK.
2. Login akun Mi (native, bukan WebView). Captcha dan 2FA (SMS/email)
   diselesaikan di APK.
3. Tekan **Kirim sesi ke server**; sesi + service token disimpan server.
4. Dashboard menampilkan saldo credit dan akun Mi. Tombol **War** menjadwalkan
   war pukul 00:00 GMT+8 (23:00 WIB); admin mengisi credit.

## Keamanan

- Sesi Mi disimpan di SharedPreferences privat aplikasi.
- Payload dikirim sebagai `LoginBundle` AES-GCM (`[versi 1][nonce 12][ciphertext]`)
  dengan kunci `SHA-256("miwar-pair:v1:" + token/kode ternormalisasi)`.
- Login klien memakai bearer token 30 hari; password di server di-hash Argon2.
- Service token diambil di HP agar autentikasi tidak berasal dari IP VPS;
  request war tetap dikirim server.

## Build

Butuh Android SDK (platform 37, build-tools 36.0.0), JDK 17+, dan Gradle 9.

```bash
ANDROID_HOME=$HOME/android-sdk ./gradlew :app:assembleDebug
```

APK hasil build: `app/build/outputs/apk/debug/app-debug.apk`.

Untuk APK release yang ditandatangani, set `ANDROID_KEYSTORE_PATH`,
`ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, dan `ANDROID_KEY_PASSWORD`.
