//! Rekonsiliasi war yang tertinggal setelah restart.
//!
//! Task war hidup di memori, jadi setelah restart baris `reserved/sent/unknown`
//! harus diselesaikan: refund bila tidak pernah terkirim atau tidak mendapat
//! akses, konsumsi credit bila `STATE_URL` menunjukkan akses sudah diberikan.

use anyhow::{Result, anyhow};
use micommunity::MiCommunityClient;
use micommunity::parsers::state_code;
use miunlock_war_core::credit::WarStatus;
use teloxide::prelude::*;
use teloxide::types::ParseMode;

use crate::bot::views;
use crate::state::AppState;
use crate::store::war_runs::OpenWarRun;
use crate::war::{runner, scheduler};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ReconcileReport {
    pub refunded: u32,
    pub consumed: u32,
    pub left_open: u32,
}

/// Selesaikan semua run yang belum terminal. Jalankan sebelum bot menerima
/// perintah baru agar tidak bersaing dengan task war yang baru dibuat.
///
/// Bila `bot` tersedia dan channel notifikasi dikonfigurasi, hasil rekonsiliasi
/// (batal/refund/akses diberikan) juga diumumkan ke channel.
pub async fn reconcile(state: &AppState, bot: Option<&Bot>) -> Result<ReconcileReport> {
    let mut report = ReconcileReport::default();

    for run in state.db.open_war_runs().await? {
        match run.status.as_str() {
            "reserved" => match settle_failed(state, &run, bot).await {
                Ok(()) => report.refunded += 1,
                Err(error) => {
                    tracing::error!("rekonsiliasi run {} gagal: {error:#}", run.id);
                    report.left_open += 1;
                }
            },
            "sent" | "unknown" => match check_granted(state, &run).await {
                Ok(true) => match settle_success(state, &run, bot).await {
                    Ok(()) => report.consumed += 1,
                    Err(error) => {
                        tracing::error!("rekonsiliasi run {} gagal: {error:#}", run.id);
                        report.left_open += 1;
                    }
                },
                Ok(false) => match settle_failed(state, &run, bot).await {
                    Ok(()) => report.refunded += 1,
                    Err(error) => {
                        tracing::error!("rekonsiliasi run {} gagal: {error:#}", run.id);
                        report.left_open += 1;
                    }
                },
                Err(error) => {
                    tracing::warn!(
                        "status run {} tidak bisa dicek ({error:#}); dibiarkan terbuka",
                        run.id
                    );
                    report.left_open += 1;
                }
            },
            _ => {}
        }
    }

    Ok(report)
}

fn status_of(run: &OpenWarRun) -> Result<WarStatus> {
    WarStatus::parse(&run.status).ok_or_else(|| anyhow!("status war tidak dikenal: {}", run.status))
}

async fn settle_failed(state: &AppState, run: &OpenWarRun, bot: Option<&Bot>) -> Result<()> {
    let from = status_of(run)?;
    state
        .db
        .record_war_result(run.id, from, WarStatus::Failed, None, None)
        .await?;
    runner::refund(state, run.tg_user_id, run.id, &run.war_date, run.credits).await?;
    let reason = if from == WarStatus::Reserved {
        "War dibatalkan; credit dikembalikan."
    } else {
        "Hasil belum pasti dan akses belum diberikan; credit dikembalikan."
    };
    notify_channel(state, bot, &run.war_date, "failed", reason, &run.label).await;
    Ok(())
}

async fn settle_success(state: &AppState, run: &OpenWarRun, bot: Option<&Bot>) -> Result<()> {
    let from = status_of(run)?;
    state
        .db
        .record_war_result(run.id, from, WarStatus::Success, None, None)
        .await?;
    notify_channel(
        state,
        bot,
        &run.war_date,
        "success",
        "Akses unlock sudah diberikan.",
        &run.label,
    )
    .await;
    Ok(())
}

/// Umumkan hasil rekonsiliasi ke channel bila dikonfigurasi; kegagalan hanya di-log.
async fn notify_channel(
    state: &AppState,
    bot: Option<&Bot>,
    war_date: &str,
    status: &str,
    reason: &str,
    account: &str,
) {
    let Some(bot) = bot else { return };
    let Some(target) = scheduler::parse_notify_target(&state.config.notify.telegram_channel) else {
        return;
    };
    let view = views::war_channel_result(war_date, status, reason, Some(account));
    if let Err(error) = bot
        .send_message(target, view.text)
        .parse_mode(ParseMode::Html)
        .await
    {
        tracing::warn!("notifikasi channel rekonsiliasi gagal: {error}");
    }
}

async fn check_granted(state: &AppState, run: &OpenWarRun) -> Result<bool> {
    let account_key = run.account_id.to_string();
    let session = state
        .sessions
        .load(&account_key)?
        .ok_or_else(|| anyhow!("sesi akun hilang"))?;
    let service = state
        .sessions
        .load_service_token(&account_key)?
        .ok_or_else(|| anyhow!("service token hilang"))?;
    let token = service
        .cookies
        .get("new_bbs_serviceToken")
        .ok_or_else(|| anyhow!("service token tidak valid"))?;

    let http = crate::http::build_client(Some(run.proxy_url.as_str()))?;
    let client = MiCommunityClient::new(http, runner::headers(&session, token)?);
    let status = client.state().await?;
    Ok(status.code == state_code::GRANTED)
}

#[cfg(test)]
mod tests {
    use miunlock_war_core::credit::WarStatus;

    use super::*;
    use crate::state::test_support::TempDir;

    #[tokio::test]
    async fn reserved_run_is_failed_and_refunded() {
        let db = crate::store::test_db().await;
        let user = crate::store::test_user(&db, 42).await;
        let account = db.add_account(user, "utama").await.unwrap();
        let run = db
            .upsert_war_run(account, "2026-12-16", 0, 1)
            .await
            .unwrap();
        db.grant(user, 1, "topup", "", "topup:1").await.unwrap();
        db.reserve(user, 1, &format!("war:{run}:hold"))
            .await
            .unwrap();
        db.transition_war_run(run, WarStatus::Scheduled, WarStatus::Reserved)
            .await
            .unwrap();

        let temp = TempDir::new();
        let state = AppState::for_test(db.clone(), temp.path());

        let report = reconcile(&state, None).await.unwrap();
        assert_eq!(
            report,
            ReconcileReport {
                refunded: 1,
                ..Default::default()
            }
        );
        assert_eq!(db.balance(user).await.unwrap(), 1);
        let stored = db.war_run(account, "2026-12-16").await.unwrap().unwrap();
        assert_eq!(stored.status, "failed");
    }
}
