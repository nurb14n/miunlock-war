//! Eksekusi satu percobaan war untuk satu akun.

use std::time::Duration;

use anyhow::{Result, anyhow};
use micommunity::MiCommunityClient;
use micommunity::parsers::{self, state_code};
use migate::PassTokenSession;
use miunlock_war_core::credit::WarStatus;
use miunlock_war_core::offset::{OffsetOutcome, QuotaDay, next_offset, quota_day, target_send_ms};
use miunlock_war_core::time::format_gmt8;
use miunlock_war_core::war::{ApplyResult, classify_apply};
use reqwest::header::{
    ACCEPT, ACCEPT_ENCODING, CONTENT_TYPE, COOKIE, HeaderMap, HeaderValue, USER_AGENT,
};
use serde_json::Value;

use crate::config::UnknownRefundPolicy;
use crate::state::AppState;
use crate::store::accounts::Account;
use crate::war::{calibrate, clock};

#[derive(Debug, Clone)]
pub struct WarOutcome {
    pub label: String,
    pub status: WarStatus,
    /// Alasan terstruktur untuk ringkasan publik (tanpa detail teknis).
    pub reason: WarReason,
    pub message: String,
    pub sent_at_ms: Option<i64>,
    pub est_arrival_ms: Option<i64>,
    pub server_ts: Option<i64>,
    pub offset_ms: i64,
}

/// Alasan hasil war yang aman ditampilkan ke channel publik.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WarReason {
    Success,
    Quota,
    AlreadyGranted,
    NotEligible,
    AccountRestricted,
    Unknown,
    Failed,
}

impl WarOutcome {
    fn new(
        account: &Account,
        status: WarStatus,
        reason: WarReason,
        message: impl Into<String>,
        offset_ms: i64,
    ) -> Self {
        Self {
            label: account.label.clone(),
            status,
            reason,
            message: message.into(),
            sent_at_ms: None,
            est_arrival_ms: None,
            server_ts: None,
            offset_ms,
        }
    }

    /// Baris detail untuk kartu hasil war.
    #[must_use]
    pub fn details(&self) -> Vec<String> {
        let mut lines = vec![format!(
            "Status: {} | offset: {} ms",
            self.status.as_str(),
            self.offset_ms
        )];
        if let Some(sent) = self.sent_at_ms {
            lines.push(format!("Kirim: {}", format_gmt8(sent)));
        }
        if let Some(arrival) = self.est_arrival_ms {
            lines.push(format!("Perkiraan tiba: {}", format_gmt8(arrival)));
        }
        if let Some(ts) = self.server_ts {
            // Skala `ts` tidak konsisten antar respons; simpan apa adanya.
            lines.push(format!("Server ts: {ts}"));
        }
        lines
    }
}

struct WarContext<'a> {
    account: &'a Account,
    run_id: i64,
}

/// Jalankan war yang sudah berstatus `reserved`.
///
/// Error sebelum request terkirim otomatis menyelesaikan run sebagai gagal dan
/// mengembalikan credit; error setelah terkirim dibiarkan `sent`/`unknown`
/// untuk rekonsiliasi.
pub async fn execute(
    state: &AppState,
    account: &Account,
    run_id: i64,
    midnight_ms: i64,
    war_date: &str,
) -> Result<WarOutcome> {
    let result = execute_inner(state, account, run_id, midnight_ms).await;

    if result.is_err() {
        if let Ok(Some(run)) = state.db.war_run(account.id, war_date).await {
            if run.status == WarStatus::Reserved.as_str() {
                tracing::warn!(
                    "war akun {} error sebelum kirim; credit dikembalikan",
                    account.id
                );
                let _ = state
                    .db
                    .settle_war_run(run_id, WarStatus::Reserved, WarStatus::Failed, None, None)
                    .await;
            }
        }
    }

    result
}

async fn execute_inner(
    state: &AppState,
    account: &Account,
    run_id: i64,
    midnight_ms: i64,
) -> Result<WarOutcome> {
    let config = &state.config;
    let account_key = account.id.to_string();

    let session = state
        .sessions
        .load(&account_key)?
        .ok_or_else(|| anyhow!("sesi akun hilang; login ulang lewat APK"))?;
    let service = state
        .sessions
        .load_service_token(&account_key)?
        .ok_or_else(|| anyhow!("service token hilang; login ulang lewat APK"))?;
    let token = service
        .cookies
        .get("new_bbs_serviceToken")
        .ok_or_else(|| anyhow!("service token tidak valid; login ulang lewat APK"))?;

    let http = crate::http::build_client(Some(&account.proxy_url))?;
    let client = MiCommunityClient::new(http, headers(&session, token)?);

    let ntp = clock::measure_ntp(&config.timing.ntp_server).await;
    let clock = clock::Clock::new(ntp.map_or(0, |sample| sample.offset_ms));
    let anchor_wall = clock.now_ms();
    let anchor = std::time::Instant::now();
    let instant_at = |wall_ms: i64| {
        anchor
            + Duration::from_millis(
                u64::try_from(wall_ms.saturating_sub(anchor_wall).max(0)).unwrap_or(0),
            )
    };

    let calibrate_before_ms = i64::try_from(config.war.calibrate_before_secs).unwrap_or(60) * 1000;
    clock::sleep_until(instant_at(midnight_ms - calibrate_before_ms)).await;

    // Ukur ulang NTP di dekat waktu kirim agar koreksi jam tidak basi.
    let clock = match clock::measure_ntp(&config.timing.ntp_server).await {
        Some(sample) if sample.round_trip_ms <= 1_000 => clock::Clock::new(sample.offset_ms),
        _ => clock,
    };
    let samples = usize::try_from(config.timing.calibration_samples).unwrap_or(7);
    let one_way_ms = match calibrate::measure_one_way_via(samples, Some(&client)).await {
        Some(value) => value,
        None => calibrate::measure_one_way(samples).await.unwrap_or(0),
    };
    let mut offset_ms = account.send_offset_ms;
    let lead_ms = one_way_ms.saturating_add(config.timing.safety_margin_ms);
    let send_target_ms = target_send_ms(midnight_ms, lead_ms, offset_ms);

    let status = client.state().await?;
    if status.code != state_code::CAN_APPLY {
        let (reason, message) = if status.code == state_code::GRANTED {
            (
                WarReason::AlreadyGranted,
                "Akun sudah punya akses unlock; credit dikembalikan.".to_string(),
            )
        } else {
            (
                WarReason::NotEligible,
                format!("Tidak bisa mengajukan: {}", status.message),
            )
        };
        state
            .db
            .settle_war_run(
                run_id,
                WarStatus::Reserved,
                WarStatus::Failed,
                None,
                Some(status.code),
            )
            .await?;
        return Ok(WarOutcome::new(
            account,
            WarStatus::Failed,
            reason,
            message,
            offset_ms,
        ));
    }

    let warmup_ms = i64::try_from(config.war.warmup_secs).unwrap_or(10) * 1000;
    clock::sleep_until(instant_at(midnight_ms - warmup_ms)).await;
    let warm_client = client.clone();
    tokio::spawn(async move {
        let _ = warm_client.state().await;
    });

    clock::sleep_until(instant_at(send_target_ms)).await;

    // Catat `sent` SEBELUM POST pertama: bila proses mati di tengah request,
    // rekonsiliasi memperlakukannya sebagai mungkin-sudah-terkirim, bukan
    // belum-pernah-kirim yang langsung di-refund.
    let first_sent_at = clock.now_ms();
    let first_est_arrival = first_sent_at.saturating_add(one_way_ms);
    state
        .db
        .mark_war_sent(run_id, first_sent_at, first_est_arrival)
        .await?;

    let max_attempts = config.war.max_post_attempts.max(1);
    let mut attempts = 0;
    let (response, sent_at_ms) = loop {
        attempts += 1;
        let sent_at = clock.now_ms();
        match client.apply_value().await {
            Ok(value) => {
                let parsed = parsers::apply(&value);
                if matches!(parsed.code, 4..=6) && attempts < max_attempts {
                    let delay_ms = if parsed.code == 5 {
                        config.war.retry_in_a_minute_delay_ms
                    } else {
                        config.war.retry_delay_ms
                    };
                    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    continue;
                }
                break (Some(value), sent_at);
            }
            Err(error) => {
                tracing::warn!("apply akun {} gagal: {error}", account.id);
                // Gagal connect/proxy/DNS: request belum terkirim, aman diulang.
                // Timeout di tengah jalan tidak diulang agar tidak dobel.
                if error.is_pre_send() && attempts < max_attempts {
                    tokio::time::sleep(Duration::from_millis(config.war.retry_delay_ms)).await;
                    continue;
                }
                break (None, sent_at);
            }
        }
    };

    let est_arrival_ms = sent_at_ms.saturating_add(one_way_ms);

    let context = WarContext { account, run_id };

    let Some(value) = response else {
        state
            .db
            .record_war_result(run_id, WarStatus::Sent, WarStatus::Unknown, None, None)
            .await?;
        return handle_unknown(
            state,
            &context,
            &client,
            offset_ms,
            sent_at_ms,
            est_arrival_ms,
            "koneksi gagal saat mengirim",
        )
        .await;
    };

    let parsed = parsers::apply(&value);
    let server_ts = value.get("ts").and_then(Value::as_i64);
    // Tanggal retry dari pesan lebih langsung daripada `ts` respons: ia menyebut
    // hari kuota mana yang kena. `ts` (detik) dipakai bila tanggal tidak ada.
    let quota_day_signal = quota_day(&parsed.message, midnight_ms);
    let response_after_midnight = match quota_day_signal {
        QuotaDay::Previous => false,
        QuotaDay::Target => true,
        QuotaDay::Unknown => server_ts
            .map(|ts| ts.saturating_mul(1000) >= midnight_ms)
            .unwrap_or(true),
    };
    let response_delay_ms = server_ts
        .map(|ts| ts.saturating_mul(1000).saturating_sub(sent_at_ms))
        .unwrap_or(0)
        .max(0);
    if let Some(ts) = server_ts {
        tracing::info!(
            account = account.id,
            code = parsed.code,
            quota_day = ?quota_day_signal,
            queue_ms = ts.saturating_mul(1000).saturating_sub(sent_at_ms),
            "hasil apply"
        );
    }
    let apply_result = classify_apply(parsed.code);

    match apply_result {
        ApplyResult::Success => {
            state
                .db
                .settle_war_run(
                    run_id,
                    WarStatus::Sent,
                    WarStatus::Success,
                    server_ts,
                    Some(parsed.code),
                )
                .await?;
            let mut outcome = WarOutcome::new(
                account,
                WarStatus::Success,
                WarReason::Success,
                parsed.message,
                offset_ms,
            );
            outcome.sent_at_ms = Some(sent_at_ms);
            outcome.est_arrival_ms = Some(est_arrival_ms);
            outcome.server_ts = server_ts;
            Ok(outcome)
        }
        ApplyResult::ApiError | ApplyResult::Unknown => {
            state
                .db
                .record_war_result(
                    run_id,
                    WarStatus::Sent,
                    WarStatus::Unknown,
                    server_ts,
                    Some(parsed.code),
                )
                .await?;
            handle_unknown(
                state,
                &context,
                &client,
                offset_ms,
                sent_at_ms,
                est_arrival_ms,
                &parsed.message,
            )
            .await
        }
        _ => {
            state
                .db
                .settle_war_run(
                    run_id,
                    WarStatus::Sent,
                    WarStatus::Failed,
                    server_ts,
                    Some(parsed.code),
                )
                .await?;

            let mut message = parsed.message;
            // Tanpa timestamp server tidak ada bukti arah geseran; biarkan offset.
            if matches!(apply_result, ApplyResult::QuotaReached) && server_ts.is_some() {
                offset_ms = next_offset(
                    offset_ms,
                    OffsetOutcome::QuotaReached {
                        response_after_midnight,
                        response_delay_ms,
                    },
                    config.offset_policy(),
                );
                state.db.set_account_offset(account.id, offset_ms).await?;
                message.push_str(&format!(" (offset baru: {offset_ms} ms)"));
            }

            let reason = match apply_result {
                ApplyResult::QuotaReached => WarReason::Quota,
                ApplyResult::AccountError => WarReason::AccountRestricted,
                _ => WarReason::Failed,
            };
            let mut outcome =
                WarOutcome::new(account, WarStatus::Failed, reason, message, offset_ms);
            outcome.sent_at_ms = Some(sent_at_ms);
            outcome.est_arrival_ms = Some(est_arrival_ms);
            outcome.server_ts = server_ts;
            Ok(outcome)
        }
    }
}

async fn handle_unknown(
    state: &AppState,
    context: &WarContext<'_>,
    client: &MiCommunityClient,
    offset_ms: i64,
    sent_at_ms: i64,
    est_arrival_ms: i64,
    note: &str,
) -> Result<WarOutcome> {
    // Bedakan "cek gagal" dari "eksplisit belum diberikan": error transport
    // tidak boleh diperlakukan sebagai bukti belum granted.
    let checked = client.state().await;
    let granted = matches!(&checked, Ok(status) if status.code == state_code::GRANTED);
    let state_check_failed = checked.is_err();

    let outcome = if state_check_failed {
        // Hasil belum pasti dan status tidak bisa dicek: tahan credit,
        // biarkan rekonsiliasi startup yang memutuskan nanti.
        WarOutcome::new(
            context.account,
            WarStatus::Unknown,
            WarReason::Unknown,
            format!(
                "Hasil tidak jelas ({note}) dan status belum bisa dicek; credit ditahan sampai rekonsiliasi."
            ),
            offset_ms,
        )
    } else if granted {
        state
            .db
            .settle_war_run(
                context.run_id,
                WarStatus::Unknown,
                WarStatus::Success,
                None,
                None,
            )
            .await?;
        WarOutcome::new(
            context.account,
            WarStatus::Success,
            WarReason::Success,
            format!("Hasil tidak jelas ({note}), tetapi state menunjukkan akses diberikan."),
            offset_ms,
        )
    } else {
        match state.config.credits.refund_on_unknown {
            UnknownRefundPolicy::Hold => WarOutcome::new(
                context.account,
                WarStatus::Unknown,
                WarReason::Unknown,
                format!("Hasil tidak jelas ({note}); credit ditahan sampai rekonsiliasi admin."),
                offset_ms,
            ),
            UnknownRefundPolicy::Reconcile | UnknownRefundPolicy::Refund => {
                state
                    .db
                    .settle_war_run(
                        context.run_id,
                        WarStatus::Unknown,
                        WarStatus::Failed,
                        None,
                        None,
                    )
                    .await?;
                WarOutcome::new(
                    context.account,
                    WarStatus::Failed,
                    WarReason::Failed,
                    format!(
                        "Hasil tidak jelas ({note}) dan akses belum diberikan; credit dikembalikan."
                    ),
                    offset_ms,
                )
            }
        }
    };

    let mut outcome = outcome;
    outcome.sent_at_ms = Some(sent_at_ms);
    outcome.est_arrival_ms = Some(est_arrival_ms);
    Ok(outcome)
}

pub(super) fn headers(session: &PassTokenSession, token: &str) -> Result<HeaderMap> {
    // Fallback versi app Mi Community; scraping Play Store bisa ditambahkan nanti.
    const VERSION_NAME: &str = "5.4.11";
    const VERSION_CODE: i32 = 500_411;

    let mut headers = HeaderMap::new();
    headers.insert(USER_AGENT, HeaderValue::from_static("okhttp/4.12.0"));
    headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
    headers.insert(ACCEPT_ENCODING, HeaderValue::from_static("gzip"));
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    let cookie = format!(
        "new_bbs_serviceToken={token};versionCode={VERSION_CODE};versionName={VERSION_NAME};deviceId={};",
        session.device_id
    );
    headers.insert(
        COOKIE,
        HeaderValue::from_str(&cookie).map_err(|error| anyhow!("cookie tidak valid: {error}"))?,
    );
    Ok(headers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_contain_device_and_token() {
        let session = PassTokenSession {
            user_id: "42".to_string(),
            pass_token: "secret".to_string(),
            device_id: "device-1".to_string(),
        };
        let headers = headers(&session, "svc-token").unwrap();
        let cookie = headers.get(COOKIE).unwrap().to_str().unwrap();
        assert!(cookie.contains("new_bbs_serviceToken=svc-token"));
        assert!(cookie.contains("deviceId=device-1"));
        assert!(!cookie.contains("secret"));
    }

    #[tokio::test]
    async fn missing_session_fails_run_and_refunds_credit() {
        use crate::state::test_support::TempDir;

        let db = crate::store::test_db().await;
        let user = crate::store::test_user(&db, 42).await;
        let account_id = db.add_account(user, "utama").await.unwrap();
        let run = db
            .upsert_war_run(account_id, "2026-12-16", 0, 1)
            .await
            .unwrap();
        db.grant(user, 1, "topup", "", "topup:1").await.unwrap();
        db.reserve_and_transition(run, user, 1).await.unwrap();
        let account = db.account_by_id(account_id).await.unwrap().unwrap();

        let temp = TempDir::new();
        let state = AppState::for_test(db.clone(), temp.path());
        let result = execute(&state, &account, run, 0, "2026-12-16").await;

        assert!(result.is_err());
        assert_eq!(db.balance(user).await.unwrap(), 1);
        let stored = db.war_run(account_id, "2026-12-16").await.unwrap().unwrap();
        assert_eq!(stored.status, "failed");
    }

    #[test]
    fn invalid_cookie_is_rejected() {
        let session = PassTokenSession {
            user_id: "42".to_string(),
            pass_token: "secret".to_string(),
            device_id: "device\n1".to_string(),
        };
        assert!(headers(&session, "svc").is_err());
    }
}
