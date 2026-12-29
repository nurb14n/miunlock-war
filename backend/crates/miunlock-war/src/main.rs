use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context;
use migate::SessionStore;
use miunlock_war::bot;
use miunlock_war::config::Config;
use miunlock_war::pairing::PairingStore;
use miunlock_war::secrets::session_key_from_env;
use miunlock_war::state::AppState;
use miunlock_war::store::Db;
use shopeepay::ShopeePayClient;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let path =
        std::env::var("MIUNLOCK_WAR_CONFIG").unwrap_or_else(|_| "miunlock-war.toml".to_string());
    let config = Config::load(&path).context("gagal memuat config")?;

    let data_dir = PathBuf::from(&config.storage.data_dir);
    std::fs::create_dir_all(&data_dir).context("gagal membuat data dir")?;

    let db_path = data_dir.join("miunlock-war.db");
    let db = Db::connect(db_path.to_str().context("path database bukan UTF-8")?)
        .await
        .context("gagal membuka database")?;
    db.migrate().await.context("gagal migrasi database")?;

    let key = session_key_from_env()?;
    let sessions = SessionStore::new(data_dir.join("sessions"), &key);

    let state = Arc::new(AppState {
        db,
        config: Arc::new(config),
        sessions: Arc::new(sessions),
        pairings: Arc::new(PairingStore::default()),
        shopeepay: Arc::new(ShopeePayClient::from_env()),
    });

    let bot = teloxide::Bot::from_env();

    // Selesaikan war yang tertinggal sebelum bot menerima jadwal baru.
    match miunlock_war::war::reconcile::reconcile(&state, Some(&bot)).await {
        Ok(report) => tracing::info!("rekonsiliasi war: {report:?}"),
        Err(error) => tracing::error!("rekonsiliasi war gagal: {error:#}"),
    }

    // Webhook API sesi berjalan di samping bot.
    let webhook_state = Arc::clone(&state);
    let webhook_bot = bot.clone();
    let bind = state.config.payments.webhook_bind.clone();
    tokio::spawn(async move {
        if let Err(error) =
            miunlock_war::payments::webhook::serve(&bind, webhook_state, webhook_bot).await
        {
            tracing::error!("webhook berhenti: {error:#}");
        }
    });

    // Poller transaksi ShopeePay: match ke invoice → kredit otomatis.
    let poller_db = state.db.clone();
    let poller_client = state.shopeepay.clone();
    tokio::spawn(miunlock_war::payments::poller::run(
        poller_db,
        poller_client,
        bot.clone(),
        state.config.security.admin_user_ids.clone(),
    ));

    // Pemantau rilis APK: umumkan versi baru ke channel bila dikonfigurasi.
    tokio::spawn(miunlock_war::release_watch::run(
        Arc::clone(&state),
        bot.clone(),
    ));

    bot::run(bot, state).await;
    Ok(())
}
