# Deploy development di Termux

> Catatan: di production `mi.mockara.my.id` sekarang dilayani tunnel
> `mockara-backend` di VPS (satu tunnel untuk Mockara dan miunlock-war). Setup di
> dokumen ini hanya untuk development dan memerlukan DNS diarahkan kembali ke
> tunnel `mockara-vps`.

Bot dan webhook berjalan di HP Termux; `cloudflared` mengekspos webhook ke
`https://mi.mockara.my.id` lewat tunnel `mockara-vps`.

## Prasyarat

```bash
pkg install rust cloudflared openssl
termux-wake-lock
```

- Token bot dari BotFather.

## Tunnel (sekali saja)

Hostname `mi.mockara.my.id` sudah diarahkan ke tunnel `mockara-vps`:

```bash
cloudflared tunnel route dns 9a03527a-bc97-4521-b8f6-9cd7282eba78 mi.mockara.my.id
```

Konfigurasi tunnel ada di `backend/deploy/termux/cloudflared.yml` (gitignored), dibuat
dari `cloudflared.yml.example`. Jangan mengubah `~/.cloudflared/config.yml`
milik tunnel `mockara-backend` yang dipakai layanan Mockara.

## Menjalankan

```bash
cp backend/deploy/termux/env.example backend/deploy/termux/dev.env
#   MIUNLOCK_WAR_SESSION_KEY=$(openssl rand -base64 32)

bash backend/deploy/termux/dev.sh
```

Skrip menjalankan tunnel lalu `cargo run -p miunlock-war`. Ctrl-C menghentikan
keduanya.


```
```

Uji pembayaran dengan simulator QRIS sandbox:

## Catatan

- Jalankan tunnel ini hanya di satu host. Bila tunnel yang sama juga berjalan di
  VPS, request bisa diarahkan ke origin yang salah.
- Jika ganti `webhook_bind` di config TOML, ubah juga `service` di
  `cloudflared.yml`.
- Data development tersimpan di `./data` (SQLite dan file sesi).
- Resolver lokal bisa masih men-cache NXDOMAIN setelah DNS dibuat; tunggu atau
  uji dengan `curl --resolve mi.mockara.my.id:443:<ip-cloudflare>`.