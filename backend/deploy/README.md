# Deploy


Untuk development di Termux (dengan `cloudflared`), lihat
[`termux/README.md`](termux/README.md).

## Langkah

1. Build binary release:
   ```bash
   cargo build --release -p miunlock-war
   ```
2. Buat user dan direktori:
   ```bash
   sudo useradd --system --home /var/lib/miunlock-war --shell /usr/sbin/nologin miunlock-war
   sudo mkdir -p /etc/miunlock-war /var/lib/miunlock-war /opt/miunlock-war
   sudo chown -R miunlock-war:miunlock-war /var/lib/miunlock-war
   sudo chmod 700 /var/lib/miunlock-war
   ```
3. Pasang binary dan config:
   ```bash
   sudo install -m 755 target/release/miunlock-war /usr/local/bin/miunlock-war
   sudo install -m 600 backend/deploy/config.example.toml /etc/miunlock-war/miunlock-war.toml
   sudo install -m 600 backend/deploy/miunlock-war.env.example /etc/miunlock-war/miunlock-war.env
   # isi token dan key, lalu:
   sudo chmod 600 /etc/miunlock-war/miunlock-war.env /etc/miunlock-war/miunlock-war.toml
   ```
   Set `data_dir = "/var/lib/miunlock-war"` di config produksi.
4. Pasang service:
   ```bash
   sudo install -m 644 backend/deploy/miunlock-war.service /etc/systemd/system/miunlock-war.service
   sudo systemctl daemon-reload
   sudo systemctl enable --now miunlock-war
   sudo journalctl -u miunlock-war -f
   ```

## Catatan

- Sinkronkan jam VPS (`chrony`); timing war bergantung pada waktu yang akurat.
- Satu instance per database. Jangan jalankan dua service dengan `data_dir` yang sama.