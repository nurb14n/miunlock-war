//! Penjadwalan war: tahan credit, catat run, lalu spawn task sampai 00:00 GMT+8.

use std::sync::Arc;

use anyhow::{Result, bail};
use miunlock_war_core::credit::WarStatus;
use miunlock_war_core::time::{next_midnight_gmt8, war_date_gmt8};
use teloxide::prelude::*;
use teloxide::types::{ChatId, ParseMode, Recipient};

use crate::state::AppState;
use crate::store::accounts::Account;
use crate::war::runner::{self, WarReason};

/// Tujuan notifikasi hasil war.
struct Notify {
    bot: Bot,
    target: Recipient,
    /// true = channel publik, pakai ringkasan tanpa detail teknis.
    channel: bool,
}

/// Parse tujuan notifikasi: `@username` channel atau id numerik.
#[must_use]
pub fn parse_notify_target(raw: &str) -> Option<Recipient> {
    let value = raw.trim();
    if value.is_empty() {
        return None;
    }
    if let Some(username) = value.strip_prefix('@') {
        if username.is_empty() {
            return None;
        }
        return Some(Recipient::ChannelUsername(value.to_string()));
    }
    value
        .parse::<i64>()
        .ok()
        .map(|id| Recipient::Id(ChatId(id)))
}

/// Channel notifikasi bila dikonfigurasi.
fn channel_target(state: &AppState) -> Option<Recipient> {
    parse_notify_target(&state.config.notify.telegram_channel)
}

/// Jadwalkan war dan kirim hasilnya ke channel notifikasi (atau chat admin).
pub async fn schedule(
    bot: Bot,
    chat_id: ChatId,
    state: Arc<AppState>,
    account: Account,
    user_id: i64,
) -> Result<(i64, i64)> {
    let (midnight_ms, war_date) = next_target();
    prepare_run(&state, &account, &war_date).await?;
    let notify = match channel_target(&state) {
        Some(target) => Notify {
            bot,
            target,
            channel: true,
        },
        None => Notify {
            bot,
            target: Recipient::Id(chat_id),
            channel: false,
        },
    };
    let run_id = schedule_at(
        Some(notify),
        state,
        account,
        user_id,
        midnight_ms,
        &war_date,
    )
    .await?;
    Ok((run_id, midnight_ms))
}

/// Seperti [`schedule`] tetapi tanpa fallback chat; notifikasi hanya dikirim
/// bila channel dikonfigurasi dan `bot` tersedia. Hasil selalu disimpan di
/// `war_runs` untuk dibaca APK klien.
pub async fn schedule_silent(
    bot: Option<Bot>,
    state: Arc<AppState>,
    account: Account,
    user_id: i64,
) -> Result<(i64, i64)> {
    let (midnight_ms, war_date) = next_target();
    prepare_run(&state, &account, &war_date).await?;
    let notify = bot.and_then(|bot| {
        channel_target(&state).map(|target| Notify {
            bot,
            target,
            channel: true,
        })
    });
    let run_id = schedule_at(notify, state, account, user_id, midnight_ms, &war_date).await?;
    Ok((run_id, midnight_ms))
}

fn next_target() -> (i64, String) {
    let midnight_ms = next_midnight_gmt8(crate::store::now_ms());
    (midnight_ms, war_date_gmt8(midnight_ms))
}

async fn prepare_run(state: &AppState, account: &Account, war_date: &str) -> Result<()> {
    if let Some(existing) = state.db.war_run(account.id, war_date).await? {
        if existing.status == WarStatus::Failed.as_str() && existing.sent_at_ms.is_none() {
            // Percobaan sebelumnya gagal sebelum dikirim dan credit sudah
            // direfund; hapus agar bisa dijadwalkan ulang dengan hold baru.
            state.db.delete_war_run(existing.id).await?;
        } else if existing.status != WarStatus::Scheduled.as_str() {
            bail!(
                "Akun ini sudah dijadwalkan/diproses untuk {war_date} (status {}).",
                existing.status
            );
        }
    }
    Ok(())
}

async fn schedule_at(
    notify: Option<Notify>,
    state: Arc<AppState>,
    account: Account,
    user_id: i64,
    midnight_ms: i64,
    war_date: &str,
) -> Result<i64> {
    let credits = i64::from(state.config.limits.credits_per_account_per_war);
    let run_id = state
        .db
        .upsert_war_run(account.id, war_date, account.send_offset_ms, credits)
        .await?;

    let hold_key = format!("war:{run_id}:hold");
    state.db.reserve(user_id, credits, &hold_key).await?;
    state
        .db
        .transition_war_run(run_id, WarStatus::Scheduled, WarStatus::Reserved)
        .await?;

    // Konfirmasi ke channel publik bahwa war sudah masuk antrean.
    if let Some(Notify {
        bot,
        target,
        channel: true,
    }) = &notify
    {
        let view = crate::bot::views::war_channel_scheduled(war_date, &account.label);
        if let Err(error) = bot
            .send_message(target.clone(), view.text)
            .parse_mode(ParseMode::Html)
            .await
        {
            tracing::warn!("notifikasi jadwal war gagal: {error}");
        }
    }

    let task_state = Arc::clone(&state);
    let task_account = account.clone();
    let task_date = war_date.to_string();
    tokio::spawn(async move {
        let result = runner::execute(
            &task_state,
            &task_account,
            user_id,
            run_id,
            midnight_ms,
            &task_date,
            credits,
        )
        .await;

        match &result {
            Ok(outcome) => {
                let _ = task_state
                    .db
                    .set_war_message(run_id, &outcome.message)
                    .await;
            }
            Err(error) => {
                let _ = task_state
                    .db
                    .set_war_message(run_id, &format!("error: {error:#}"))
                    .await;
            }
        }

        if let Some(notify) = notify {
            let view = if notify.channel {
                let (status, reason) = match &result {
                    Ok(outcome) => channel_summary(outcome.status, outcome.reason),
                    Err(_) => ("failed", "Permohonan gagal. Detail tersedia di aplikasi."),
                };
                crate::bot::views::war_channel_result(
                    &task_date,
                    status,
                    reason,
                    Some(&task_account.label),
                )
            } else {
                match result {
                    Ok(outcome) => crate::bot::views::war_result(
                        &outcome.label,
                        outcome.status == WarStatus::Success,
                        &outcome.message,
                        &outcome.details(),
                    ),
                    Err(error) => crate::bot::views::war_result(
                        &task_account.label,
                        false,
                        &format!("Gagal: {error:#}"),
                        &[],
                    ),
                }
            };
            if let Err(error) = notify
                .bot
                .send_message(notify.target, view.text)
                .parse_mode(ParseMode::Html)
                .reply_markup(view.markup)
                .await
            {
                tracing::warn!("notifikasi hasil war gagal: {error}");
            }
        }
    });

    Ok(run_id)
}

/// Ringkasan status war untuk channel publik (tanpa detail teknis).
fn channel_summary(status: WarStatus, reason: WarReason) -> (&'static str, &'static str) {
    match status {
        WarStatus::Success => ("success", "Permohonan unlock berhasil dikirim."),
        WarStatus::Unknown => ("unknown", "Hasil belum pasti; menunggu konfirmasi server."),
        _ => match reason {
            WarReason::Quota => ("failed", "Kuota harian Xiaomi habis; coba lagi besok."),
            WarReason::AlreadyGranted => (
                "failed",
                "Akun sudah punya akses unlock; credit dikembalikan.",
            ),
            WarReason::NotEligible => ("failed", "Akun belum memenuhi syarat war; cek aplikasi."),
            WarReason::AccountRestricted => ("failed", "Akun dibatasi Xiaomi; coba lagi nanti."),
            _ => ("failed", "Permohonan gagal. Detail tersedia di aplikasi."),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_notify_targets() {
        assert_eq!(
            parse_notify_target("@miunlock_community"),
            Some(Recipient::ChannelUsername(
                "@miunlock_community".to_string()
            ))
        );
        assert_eq!(
            parse_notify_target("-1006007141392"),
            Some(Recipient::Id(ChatId(-1006007141392)))
        );
        assert_eq!(parse_notify_target("  "), None);
        assert_eq!(parse_notify_target("bukan-id"), None);
        assert_eq!(parse_notify_target("@"), None);
    }

    #[test]
    fn channel_summary_hides_technical_details() {
        assert_eq!(
            channel_summary(WarStatus::Success, WarReason::Success),
            ("success", "Permohonan unlock berhasil dikirim.")
        );
        assert_eq!(
            channel_summary(WarStatus::Failed, WarReason::Quota),
            ("failed", "Kuota harian Xiaomi habis; coba lagi besok.")
        );
        assert_eq!(
            channel_summary(WarStatus::Failed, WarReason::AlreadyGranted),
            (
                "failed",
                "Akun sudah punya akses unlock; credit dikembalikan."
            )
        );
        assert_eq!(
            channel_summary(WarStatus::Failed, WarReason::Failed),
            ("failed", "Permohonan gagal. Detail tersedia di aplikasi.")
        );
        assert_eq!(
            channel_summary(WarStatus::Unknown, WarReason::Unknown),
            ("unknown", "Hasil belum pasti; menunggu konfirmasi server.")
        );
    }
}
