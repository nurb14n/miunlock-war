# Deploy Docker (VPS yang sama dengan Mockara)

Container hanya memakai port loopback `127.0.0.1:8081` dan volume bernama,
jadi tidak bentrok dengan layanan Mockara.

## Persiapan

```bash
cd backend/deploy/docker
cp miunlock-war.env.example miunlock-war.env
chmod 600 miunlock-war.env
# edit config.toml: allowed_user_ids, admin_user_ids
```

## Build dan jalankan

```bash
docker compose -f backend/deploy/docker/compose.yml up -d --build
docker compose -f backend/deploy/docker/compose.yml logs -f
```

Build image membutuhkan ±2 GB RAM (kompilasi Rust). Jika VPS terbatas,
build di mesin lain lalu push ke registry dan ganti `build:` dengan `image:`.


Container mendengarkan `0.0.0.0:8081` di dalam, dipetakan ke
`127.0.0.1:8081` di host. Arahkan hostname webhook (mis.
`mi.mockara.my.id`) ke port itu lewat reverse proxy/tunnel yang sudah ada di

```
```

Health check tersedia di `GET /healthz`.

## Operasional

- Data (SQLite + sesi) ada di volume `miunlock-war-data`; backup dengan
  `docker run --rm -v miunlock-war-data:/data -v "$PWD":/backup debian tar czf /backup/miunlock-war-data.tgz /data`.
- Update: `git pull && docker compose -f backend/deploy/docker/compose.yml up -d --build`.
- Satu container per database; jangan menjalankan dua instance dengan volume sama.
- APK login tetap di HP; sesi dan service token dikirim lewat API `/v1/session` (bearer token akun klien).