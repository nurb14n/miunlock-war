//! Endpoint API sesi untuk APK klien.

use std::sync::Arc;

use anyhow::Result;
use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::HeaderMap;
use axum::http::header::AUTHORIZATION;
use axum::routing::{get, post};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use teloxide::prelude::*;

use crate::state::AppState;
use miunlock_war_core::time::format_gmt8;

type HmacSha256 = Hmac<Sha256>;

#[derive(Clone)]
struct WebhookState {
    app: Arc<AppState>,
    bot: Bot,
}

/// Jalankan server webhook (biasanya di belakang Caddy/nginx).
pub async fn serve(bind: &str, app: Arc<AppState>, bot: Bot) -> Result<()> {
    // Batasi body agar payload raksasa tidak menekan RAM webhook.
    let router = Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/v1/auth/register", post(register))
        .route("/v1/auth/login", post(login))
        .route("/v1/session", post(session_upload))
        .route("/v1/me", get(me))
        .route("/v1/packages", get(list_client_packages))
        .route("/v1/war", post(start_war))
        .route("/v1/account/rename", post(rename_account))
        .route("/v1/account/remove", post(remove_account))
        .route("/v1/pay/mockara", post(create_mockara_invoice))
        .route("/v1/invoices/pending", get(list_pending_invoices))
        .route("/v1/invoices/cancel", post(cancel_pending_invoice))
        .route("/v1/webhooks/mockara", post(mockara_webhook))
        .layer(DefaultBodyLimit::max(2 * 1024 * 1024))
        .with_state(WebhookState { app, bot });

    let listener = tokio::net::TcpListener::bind(bind).await?;
    tracing::info!("API/webhook mendengarkan di {bind}");
    axum::serve(listener, router).await?;
    Ok(())
}

#[derive(Debug, Deserialize)]
struct SessionRequest {
    #[serde(default)]
    pair_id: String,
    payload: String,
}

#[derive(Debug, Serialize)]
struct SessionResponse {
    ok: bool,
    message: String,
}

#[derive(Debug, Deserialize)]
struct AuthRequest {
    email: String,
    password: String,
}

#[derive(Debug, Serialize)]
struct AuthResponse {
    ok: bool,
    message: String,
    token: Option<String>,
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(str::trim)
        .filter(|token| !token.is_empty())
}

fn auth_error(message: &str) -> Json<AuthResponse> {
    Json(AuthResponse {
        ok: false,
        message: message.to_string(),
        token: None,
    })
}

async fn issue_token(state: &WebhookState, user_id: i64) -> Json<AuthResponse> {
    let (token, token_hash) = crate::client_auth::new_session_token();
    let expires_at_ms = crate::store::now_ms() + crate::client_auth::SESSION_TTL_MS;
    match state
        .app
        .db
        .create_client_session(user_id, &token_hash, expires_at_ms)
        .await
    {
        Ok(()) => Json(AuthResponse {
            ok: true,
            message: "Berhasil.".to_string(),
            token: Some(token),
        }),
        Err(error) => auth_error(&format!("Gagal membuat sesi: {error}")),
    }
}

async fn register(
    State(state): State<WebhookState>,
    Json(request): Json<AuthRequest>,
) -> Json<AuthResponse> {
    let email = crate::client_auth::normalize_email(&request.email);
    if !email.contains('@') || email.len() > 254 {
        return auth_error("Email tidak valid.");
    }
    if request.password.chars().count() < 8 {
        return auth_error("Password minimal 8 karakter.");
    }
    let hash = match crate::client_auth::hash_password(&request.password) {
        Ok(hash) => hash,
        Err(error) => return auth_error(&format!("Gagal memproses password: {error}")),
    };

    match state.app.db.create_client(&email, &hash).await {
        Ok(user_id) => issue_token(&state, user_id).await,
        Err(crate::store::StoreError::EmailTaken) => auth_error("Email sudah terdaftar."),
        Err(error) => auth_error(&format!("Gagal mendaftar: {error}")),
    }
}

async fn login(
    State(state): State<WebhookState>,
    Json(request): Json<AuthRequest>,
) -> Json<AuthResponse> {
    let email = crate::client_auth::normalize_email(&request.email);
    let credentials = match state.app.db.client_credentials(&email).await {
        Ok(credentials) => credentials,
        Err(error) => return auth_error(&format!("Gagal login: {error}")),
    };
    let Some((user_id, hash)) = credentials else {
        return auth_error("Email atau password salah.");
    };
    if !crate::client_auth::verify_password(&hash, &request.password) {
        return auth_error("Email atau password salah.");
    }
    issue_token(&state, user_id).await
}

/// Impor sesi Mi yang dikirim APK.
///
/// Klien memakai token bearer dari `/v1/auth/login`. Jalur `pair_id` tetap
/// didukung untuk bot/admin.
async fn session_upload(
    State(state): State<WebhookState>,
    headers: HeaderMap,
    Json(request): Json<SessionRequest>,
) -> Json<SessionResponse> {
    if let Some(token) = bearer(&headers) {
        let token_hash = crate::client_auth::hash_token(token);
        let user_id = match state
            .app
            .db
            .user_by_session(&token_hash, crate::store::now_ms())
            .await
        {
            Ok(Some(user_id)) => user_id,
            Ok(None) => {
                return Json(SessionResponse {
                    ok: false,
                    message: "Sesi login kedaluwarsa. Login ulang di aplikasi.".to_string(),
                });
            }
            Err(error) => {
                return Json(SessionResponse {
                    ok: false,
                    message: format!("Gagal memeriksa sesi: {error}"),
                });
            }
        };
        let tg_user_id = match state.app.db.telegram_id(user_id).await {
            Ok(Some(tg_id)) => tg_id,
            Ok(None) => {
                return Json(SessionResponse {
                    ok: false,
                    message: "Akun klien tidak ditemukan.".to_string(),
                });
            }
            Err(error) => {
                return Json(SessionResponse {
                    ok: false,
                    message: format!("Gagal memuat akun: {error}"),
                });
            }
        };
        let key = crate::pairing::derive_key(token);
        return match crate::session_import::import_session(
            &state.app,
            &key,
            tg_user_id,
            None,
            &request.payload,
        )
        .await
        {
            Ok(outcome) => {
                let ok = matches!(
                    outcome,
                    crate::session_import::SessionImport::Imported { .. }
                );
                Json(SessionResponse {
                    ok,
                    message: outcome.message(),
                })
            }
            Err(error) => Json(SessionResponse {
                ok: false,
                message: format!("Gagal menyimpan sesi: {error}"),
            }),
        };
    }

    let Some(pairing) = state.app.pairings.lookup_any(&request.pair_id) else {
        return Json(SessionResponse {
            ok: false,
            message: "Kode pairing tidak valid atau kedaluwarsa.".to_string(),
        });
    };

    match crate::session_import::import_session(
        &state.app,
        &pairing.key,
        pairing.tg_user_id,
        pairing.account_id,
        &request.payload,
    )
    .await
    {
        Ok(outcome) => {
            let imported = matches!(
                outcome,
                crate::session_import::SessionImport::Imported { .. }
            );
            if imported {
                state.app.pairings.remove(&request.pair_id);
            }
            Json(SessionResponse {
                ok: imported,
                message: outcome.message(),
            })
        }
        Err(error) => Json(SessionResponse {
            ok: false,
            message: format!("Gagal menyimpan sesi: {error}"),
        }),
    }
}

#[derive(Debug, Serialize)]
struct WarView {
    war_date: String,
    status: String,
    result_code: Option<i64>,
    sent_at_ms: Option<i64>,
    server_ts: Option<i64>,
    message: String,
}

#[derive(Debug, Serialize)]
struct AccountView {
    label: String,
    xiaomi_user_id: Option<String>,
    enabled: bool,
    send_offset_ms: i64,
    last_war: Option<WarView>,
}

#[derive(Debug, Serialize)]
struct MeResponse {
    ok: bool,
    message: String,
    email: String,
    credits: i64,
    max_accounts: i64,
    accounts: Vec<AccountView>,
}

impl MeResponse {
    fn error(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            message: message.into(),
            email: String::new(),
            credits: 0,
            max_accounts: 0,
            accounts: Vec::new(),
        }
    }
}

#[derive(Debug, Deserialize)]
struct WarRequest {
    label: String,
}

#[derive(Debug, Serialize)]
struct WarResponse {
    ok: bool,
    message: String,
}

#[derive(Debug, Deserialize)]
struct AccountRenameRequest {
    label: String,
    name: String,
}

#[derive(Debug, Deserialize)]
struct AccountRequest {
    label: String,
}

#[derive(Debug, Serialize)]
struct AccountResponse {
    ok: bool,
    message: String,
}

impl AccountResponse {
    fn new(ok: bool, message: impl Into<String>) -> Self {
        Self {
            ok,
            message: message.into(),
        }
    }
}

async fn client_user(state: &WebhookState, headers: &HeaderMap) -> Result<Option<i64>, String> {
    let Some(token) = bearer(headers) else {
        return Ok(None);
    };
    let token_hash = crate::client_auth::hash_token(token);
    state
        .app
        .db
        .user_by_session(&token_hash, crate::store::now_ms())
        .await
        .map_err(|error| format!("Gagal memeriksa sesi: {error}"))
}

/// Ringkasan akun klien: saldo credit, akun Mi, dan war terakhir.
async fn me(State(state): State<WebhookState>, headers: HeaderMap) -> Json<MeResponse> {
    let user_id = match client_user(&state, &headers).await {
        Ok(Some(user_id)) => user_id,
        Ok(None) => return Json(MeResponse::error("Login diperlukan.")),
        Err(message) => return Json(MeResponse::error(message)),
    };

    let email = state
        .app
        .db
        .client_email(user_id)
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
    let credits = match state.app.db.balance(user_id).await {
        Ok(credits) => credits,
        Err(error) => return Json(MeResponse::error(format!("Gagal membaca credit: {error}"))),
    };
    let accounts = match state.app.db.list_accounts(user_id).await {
        Ok(accounts) => accounts,
        Err(error) => return Json(MeResponse::error(format!("Gagal membaca akun: {error}"))),
    };

    let mut views = Vec::with_capacity(accounts.len());
    for account in accounts {
        let last_war = state
            .app
            .db
            .latest_war_run(account.id)
            .await
            .ok()
            .flatten()
            .map(|run| WarView {
                war_date: run.war_date,
                status: run.status,
                result_code: run.result_code,
                sent_at_ms: run.sent_at_ms,
                server_ts: run.server_ts,
                message: run.message,
            });
        views.push(AccountView {
            label: account.label,
            xiaomi_user_id: account.xiaomi_user_id,
            enabled: account.enabled,
            send_offset_ms: account.send_offset_ms,
            last_war,
        });
    }

    Json(MeResponse {
        ok: true,
        message: String::new(),
        email,
        credits,
        max_accounts: i64::from(state.app.config.limits.max_accounts_per_user),
        accounts: views,
    })
}

/// Jadwalkan war untuk akun milik klien yang sedang login.
async fn start_war(
    State(state): State<WebhookState>,
    headers: HeaderMap,
    Json(request): Json<WarRequest>,
) -> Json<WarResponse> {
    let user_id = match client_user(&state, &headers).await {
        Ok(Some(user_id)) => user_id,
        Ok(None) => {
            return Json(WarResponse {
                ok: false,
                message: "Login diperlukan.".to_string(),
            });
        }
        Err(message) => {
            return Json(WarResponse { ok: false, message });
        }
    };

    let Some(account) = state
        .app
        .db
        .account_by_label(user_id, request.label.trim())
        .await
        .ok()
        .flatten()
    else {
        return Json(WarResponse {
            ok: false,
            message: "Akun tidak ditemukan.".to_string(),
        });
    };

    match state.app.db.count_active_war_runs(user_id).await {
        Ok(active) if active >= i64::from(state.app.config.limits.max_concurrent_wars) => {
            return Json(WarResponse {
                ok: false,
                message: "Batas war aktif tercapai; tunggu war lain selesai.".to_string(),
            });
        }
        Ok(_) => {}
        Err(error) => {
            return Json(WarResponse {
                ok: false,
                message: format!("Gagal memeriksa war aktif: {error}"),
            });
        }
    }

    match crate::war::scheduler::schedule_silent(
        Some(state.bot.clone()),
        Arc::clone(&state.app),
        account,
        user_id,
    )
    .await
    {
        Ok((_, midnight_ms)) => Json(WarResponse {
            ok: true,
            message: format!("War dijadwalkan pada {}.", format_gmt8(midnight_ms)),
        }),
        Err(error) => Json(WarResponse {
            ok: false,
            message: format!("Gagal menjadwalkan war: {error}"),
        }),
    }
}

/// Ganti nama (label) akun Mi milik klien yang sedang login.
async fn rename_account(
    State(state): State<WebhookState>,
    headers: HeaderMap,
    Json(request): Json<AccountRenameRequest>,
) -> Json<AccountResponse> {
    let user_id = match client_user(&state, &headers).await {
        Ok(Some(user_id)) => user_id,
        Ok(None) => return Json(AccountResponse::new(false, "Login diperlukan.")),
        Err(message) => return Json(AccountResponse::new(false, message)),
    };
    let label = request.label.trim();
    let name = request.name.trim();
    if name.is_empty() || name.chars().count() > 32 {
        return Json(AccountResponse::new(
            false,
            "Nama akun harus 1-32 karakter.",
        ));
    }

    match state.app.db.rename_account(user_id, label, name).await {
        Ok(true) => Json(AccountResponse::new(true, "Nama akun diganti.")),
        Ok(false) => Json(AccountResponse::new(false, "Akun tidak ditemukan.")),
        Err(crate::store::StoreError::DuplicateLabel) => {
            Json(AccountResponse::new(false, "Nama akun sudah dipakai."))
        }
        Err(error) => Json(AccountResponse::new(
            false,
            format!("Gagal mengganti nama: {error}"),
        )),
    }
}

/// Hapus akun Mi milik klien beserta sesi tersimpannya.
///
/// Ditolak jika masih ada war aktif; riwayat war ikut terhapus lewat cascade.
async fn remove_account(
    State(state): State<WebhookState>,
    headers: HeaderMap,
    Json(request): Json<AccountRequest>,
) -> Json<AccountResponse> {
    let user_id = match client_user(&state, &headers).await {
        Ok(Some(user_id)) => user_id,
        Ok(None) => return Json(AccountResponse::new(false, "Login diperlukan.")),
        Err(message) => return Json(AccountResponse::new(false, message)),
    };
    let label = request.label.trim();
    let Some(account) = state
        .app
        .db
        .account_by_label(user_id, label)
        .await
        .ok()
        .flatten()
    else {
        return Json(AccountResponse::new(false, "Akun tidak ditemukan."));
    };

    match state
        .app
        .db
        .count_active_war_runs_for_account(account.id)
        .await
    {
        Ok(active) if active > 0 => {
            return Json(AccountResponse::new(
                false,
                "Masih ada war aktif untuk akun ini. Tunggu war selesai.",
            ));
        }
        Ok(_) => {}
        Err(error) => {
            return Json(AccountResponse::new(
                false,
                format!("Gagal memeriksa war aktif: {error}"),
            ));
        }
    }

    match state.app.db.remove_account(user_id, label).await {
        Ok(true) => {
            if let Err(error) = state.app.sessions.remove(&account.id.to_string()) {
                tracing::warn!("gagal menghapus sesi akun {}: {error}", account.id);
            }
            Json(AccountResponse::new(true, "Akun Mi dihapus."))
        }
        Ok(false) => Json(AccountResponse::new(false, "Akun tidak ditemukan.")),
        Err(error) => Json(AccountResponse::new(
            false,
            format!("Gagal menghapus akun: {error}"),
        )),
    }
}

#[derive(Debug, Deserialize)]
struct CreateMockaraRequest {
    package_id: i64,
}

#[derive(Debug, Serialize)]
struct MockaraResponse {
    ok: bool,
    message: String,
    invoice_id: Option<i64>,
    amount_idr: Option<i64>,
    credits: Option<i64>,
    qr_payload: Option<String>,
    /// "dynamic" — jenis QR pada qr_payload.
    qr_kind: String,
    invoice_expires_at_ms: Option<i64>,
}

#[derive(Debug, Serialize)]
struct PackageView {
    id: i64,
    name: String,
    credits: i64,
    price_idr: i64,
}

#[derive(Debug, Serialize)]
struct PackagesResponse {
    ok: bool,
    message: String,
    packages: Vec<PackageView>,
}

/// Daftar paket aktif untuk klien yang login (dipakai aplikasi Android).
async fn list_client_packages(
    State(state): State<WebhookState>,
    headers: HeaderMap,
) -> Json<PackagesResponse> {
    let user_id = match client_user(&state, &headers).await {
        Ok(Some(user_id)) => user_id,
        Ok(None) => {
            return Json(PackagesResponse {
                ok: false,
                message: "Login diperlukan.".to_string(),
                packages: Vec::new(),
            });
        }
        Err(message) => {
            return Json(PackagesResponse {
                ok: false,
                message,
                packages: Vec::new(),
            });
        }
    };
    let _ = user_id;
    match state.app.db.list_active_packages().await {
        Ok(packages) => Json(PackagesResponse {
            ok: true,
            message: String::new(),
            packages: packages
                .into_iter()
                .map(|package| PackageView {
                    id: package.id,
                    name: package.name,
                    credits: package.credits,
                    price_idr: package.price_idr,
                })
                .collect(),
        }),
        Err(error) => Json(PackagesResponse {
            ok: false,
            message: format!("Gagal membaca paket: {error}"),
            packages: Vec::new(),
        }),
    }
}

#[derive(Debug, Serialize)]
struct PendingInvoiceView {
    invoice_id: i64,
    package_id: i64,
    package_name: String,
    credits: i64,
    amount_idr: i64,
    status: String,
    expires_at_ms: i64,
    order_id: Option<String>,
    qr_string: Option<String>,
}

#[derive(Debug, Serialize)]
struct PendingInvoicesResponse {
    ok: bool,
    message: String,
    invoices: Vec<PendingInvoiceView>,
}

#[derive(Debug, Deserialize)]
struct CancelInvoiceRequest {
    invoice_id: i64,
}

#[derive(Debug, Serialize)]
struct CancelInvoiceResponse {
    ok: bool,
    message: String,
}

fn verify_mockara_signature(
    secret: &str,
    timestamp: &str,
    body: &[u8],
    signature_header: &str,
) -> bool {
    if secret.is_empty() || timestamp.is_empty() || signature_header.is_empty() {
        return false;
    }
    let sig = signature_header
        .strip_prefix("sha256=")
        .unwrap_or(signature_header);
    let Ok(mut mac) = HmacSha256::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(timestamp.as_bytes());
    mac.update(b".");
    mac.update(body);
    let expected = hex::encode(mac.finalize().into_bytes());
    // constant-time compare
    if expected.len() != sig.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for (a, b) in expected.bytes().zip(sig.bytes()) {
        diff |= a ^ b;
    }
    diff == 0
}

async fn mockara_webhook(
    State(state): State<WebhookState>,
    headers: HeaderMap,
    body: Bytes,
) -> Json<serde_json::Value> {
    let secret = std::env::var("MOCKARA_WEBHOOK_SECRET").unwrap_or_default();
    let timestamp = headers
        .get("x-mockara-timestamp")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let signature = headers
        .get("x-mockara-signature")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    if !verify_mockara_signature(&secret, timestamp, &body, signature) {
        tracing::warn!("webhook mockara ditolak: signature tidak valid");
        return Json(serde_json::json!({"ok": false, "error": "invalid signature"}));
    }

    let payload: serde_json::Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => return Json(serde_json::json!({"ok": false, "error": "invalid json"})),
    };

    let order_id = payload
        .get("project_order_id")
        .or_else(|| payload.get("order_id"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let status = payload.get("status").and_then(|v| v.as_str()).unwrap_or("");
    let tx_id = payload
        .get("transaction_id")
        .and_then(|v| v.as_str())
        .unwrap_or("");

    if order_id.is_empty() {
        return Json(serde_json::json!({"ok": true, "ignored": "missing order_id"}));
    }

    if status != "settlement" {
        return Json(serde_json::json!({"ok": true, "ignored": status}));
    }

    match state.app.db.payment_invoice_by_order_id(order_id).await {
        Ok(Some(invoice)) => {
            if invoice.status == "pending" {
                let transaction_id = if tx_id.is_empty() { order_id } else { tx_id };
                if let Err(error) = state
                    .app
                    .db
                    .mark_payment_seen(transaction_id, invoice.amount_idr, Some(invoice.id))
                    .await
                {
                    tracing::warn!("webhook mockara: gagal mark seen: {error}");
                }
                if let Err(error) = state
                    .app
                    .db
                    .mark_invoice_paid(invoice.id, transaction_id)
                    .await
                {
                    tracing::warn!("webhook mockara: gagal mark paid: {error}");
                    return Json(serde_json::json!({"ok": false, "error": "db error"}));
                }
                tracing::info!(
                    "webhook mockara: invoice {} lunas via webhook (order {})",
                    invoice.id,
                    order_id
                );
            }
        }
        Ok(None) => {
            tracing::warn!("webhook mockara: order {} tidak cocok invoice", order_id);
        }
        Err(error) => {
            tracing::warn!("webhook mockara: db error: {error}");
            return Json(serde_json::json!({"ok": false, "error": "db error"}));
        }
    }

    Json(serde_json::json!({"ok": true}))
}

async fn list_pending_invoices(
    State(state): State<WebhookState>,
    headers: HeaderMap,
) -> Json<PendingInvoicesResponse> {
    let user_id = match client_user(&state, &headers).await {
        Ok(Some(user_id)) => user_id,
        Ok(None) => {
            return Json(PendingInvoicesResponse {
                ok: false,
                message: "Login diperlukan.".to_string(),
                invoices: Vec::new(),
            });
        }
        Err(message) => {
            return Json(PendingInvoicesResponse {
                ok: false,
                message,
                invoices: Vec::new(),
            });
        }
    };

    match state.app.db.pending_invoices_for_user(user_id).await {
        Ok(invoices) => {
            let mut views = Vec::with_capacity(invoices.len());
            for inv in invoices {
                let package_name = state
                    .app
                    .db
                    .package_by_id(inv.package_id)
                    .await
                    .ok()
                    .flatten()
                    .map(|package| package.name)
                    .unwrap_or_else(|| format!("Paket #{}", inv.package_id));
                views.push(PendingInvoiceView {
                    invoice_id: inv.id,
                    package_id: inv.package_id,
                    package_name,
                    credits: inv.credits,
                    amount_idr: inv.amount_idr,
                    status: inv.status,
                    expires_at_ms: inv.expires_at_ms,
                    order_id: inv.order_id,
                    qr_string: None,
                });
            }
            Json(PendingInvoicesResponse {
                ok: true,
                message: String::new(),
                invoices: views,
            })
        }
        Err(error) => Json(PendingInvoicesResponse {
            ok: false,
            message: format!("Gagal membaca invoice: {error}"),
            invoices: Vec::new(),
        }),
    }
}

/// Batalkan invoice: best-effort cancel di gateway lalu expire lokal.
async fn cancel_invoice_record(
    state: &WebhookState,
    inv: &crate::store::payment::PaymentInvoice,
) -> Result<(), String> {
    if let Some(order_id) = inv.order_id.as_deref() {
        if let Err(error) = state.app.mockara.cancel_transaction(order_id).await {
            tracing::warn!(
                "cancel mockara order {} gagal (lanjut expire lokal): {error}",
                order_id
            );
        }
    }
    state
        .app
        .db
        .expire_payment_invoice(inv.id)
        .await
        .map_err(|error| format!("Gagal membatalkan invoice: {error}"))
}

async fn cancel_pending_invoice(
    State(state): State<WebhookState>,
    headers: HeaderMap,
    Json(request): Json<CancelInvoiceRequest>,
) -> Json<CancelInvoiceResponse> {
    let user_id = match client_user(&state, &headers).await {
        Ok(Some(user_id)) => user_id,
        Ok(None) => {
            return Json(CancelInvoiceResponse {
                ok: false,
                message: "Login diperlukan.".to_string(),
            });
        }
        Err(message) => return Json(CancelInvoiceResponse { ok: false, message }),
    };

    let inv = match state.app.db.payment_invoice_by_id(request.invoice_id).await {
        Ok(Some(inv)) => inv,
        Ok(None) => {
            return Json(CancelInvoiceResponse {
                ok: false,
                message: "Invoice tidak ditemukan.".to_string(),
            });
        }
        Err(error) => {
            return Json(CancelInvoiceResponse {
                ok: false,
                message: format!("Gagal membaca invoice: {error}"),
            });
        }
    };
    if inv.tg_user_id != user_id {
        return Json(CancelInvoiceResponse {
            ok: false,
            message: "Invoice tidak ditemukan.".to_string(),
        });
    }
    if inv.status != "pending" {
        return Json(CancelInvoiceResponse {
            ok: false,
            message: "Invoice sudah tidak pending.".to_string(),
        });
    }

    if let Err(message) = cancel_invoice_record(&state, &inv).await {
        return Json(CancelInvoiceResponse { ok: false, message });
    }
    Json(CancelInvoiceResponse {
        ok: true,
        message: "Invoice dibatalkan.".to_string(),
    })
}
/// Buat invoice + charge Mockara Gateway untuk satu paket.
///
/// Korelasi transaksi dengan invoice lewat `order_id` unik per invoice
/// (`mw-<invoice_id>`).
async fn create_mockara_invoice(
    State(state): State<WebhookState>,
    headers: HeaderMap,
    Json(request): Json<CreateMockaraRequest>,
) -> Json<MockaraResponse> {
    let user_id = match client_user(&state, &headers).await {
        Ok(Some(user_id)) => user_id,
        Ok(None) => {
            return Json(MockaraResponse {
                ok: false,
                invoice_id: None,
                amount_idr: None,
                credits: None,
                qr_payload: None,
                qr_kind: String::new(),
                invoice_expires_at_ms: None,
                message: "Login diperlukan.".to_string(),
            });
        }
        Err(message) => {
            return Json(MockaraResponse {
                ok: false,
                invoice_id: None,
                amount_idr: None,
                credits: None,
                qr_payload: None,
                qr_kind: String::new(),
                invoice_expires_at_ms: None,
                message,
            });
        }
    };

    let Some(package) = state
        .app
        .db
        .package_by_id(request.package_id)
        .await
        .ok()
        .flatten()
    else {
        return Json(MockaraResponse {
            ok: false,
            invoice_id: None,
            amount_idr: None,
            credits: None,
            qr_payload: None,
            qr_kind: String::new(),
            invoice_expires_at_ms: None,
            message: "Paket tidak ditemukan.".to_string(),
        });
    };
    if !package.active {
        return Json(MockaraResponse {
            ok: false,
            invoice_id: None,
            amount_idr: None,
            credits: None,
            qr_payload: None,
            qr_kind: String::new(),
            invoice_expires_at_ms: None,
            message: "Paket tidak aktif.".to_string(),
        });
    }

    // Satu user hanya punya satu pembayaran pending: saat membeli paket lain,
    // invoice pending paket lama dibatalkan otomatis (gateway + lokal).
    match state.app.db.pending_invoices_for_user(user_id).await {
        Ok(pending) => {
            for old in pending
                .into_iter()
                .filter(|inv| inv.package_id != package.id || inv.amount_idr != package.price_idr)
            {
                if let Err(message) = cancel_invoice_record(&state, &old).await {
                    tracing::warn!(
                        "gagal membatalkan invoice pending {} sebelum beli paket {}: {message}",
                        old.id,
                        package.id
                    );
                }
            }
        }
        Err(error) => {
            tracing::warn!(
                "gagal membaca invoice pending user {} sebelum beli paket {}: {error}",
                user_id,
                package.id
            );
        }
    }

    // Invoice berumur 24 jam; charge QRIS (Midtrans Core API QRIS via
    // gateway) berumur 30 menit.
    const INVOICE_TTL_MS: i64 = 24 * 60 * 60 * 1000;
    const QR_EXPIRY_SECS: i64 = 30 * 60;
    let invoice = match state
        .app
        .db
        .create_payment_invoice(user_id, package.id, INVOICE_TTL_MS)
        .await
    {
        Ok(invoice) => invoice,
        Err(error) => {
            return Json(MockaraResponse {
                ok: false,
                invoice_id: None,
                amount_idr: None,
                credits: None,
                qr_payload: None,
                qr_kind: String::new(),
                invoice_expires_at_ms: None,
                message: format!("Gagal membuat invoice: {error}"),
            });
        }
    };

    // `order_id` unik per invoice; charge idempotent per (order_id, amount).
    let order_id = format!("mw-{}", invoice.id);
    let charge = match state
        .app
        .mockara
        .create_charge(&order_id, invoice.amount_idr, QR_EXPIRY_SECS)
        .await
    {
        Ok(charge) => charge,
        Err(error) => {
            tracing::warn!(
                "gagal membuat charge Mockara untuk invoice {}: {error}",
                invoice.id
            );
            return Json(MockaraResponse {
                ok: false,
                invoice_id: Some(invoice.id),
                amount_idr: Some(invoice.amount_idr),
                credits: Some(invoice.credits),
                qr_payload: None,
                qr_kind: String::new(),
                invoice_expires_at_ms: Some(invoice.expires_at_ms),
                message: format!("Gagal membuat charge Mockara: {error}"),
            });
        }
    };

    // Simpan korelasi order_id + transaction_id milik charge.
    if let Err(error) = state
        .app
        .db
        .set_payment_invoice_order(invoice.id, &order_id, &charge.transaction_id)
        .await
    {
        tracing::warn!("gagal menyimpan order_id invoice {}: {error}", invoice.id);
    }

    let qr_payload = charge.qr_string().map(str::to_string);
    Json(MockaraResponse {
        ok: true,
        invoice_id: Some(invoice.id),
        amount_idr: Some(invoice.amount_idr),
        credits: Some(invoice.credits),
        qr_payload,
        qr_kind: "dynamic".to_string(),
        invoice_expires_at_ms: Some(invoice.expires_at_ms),
        message: format!(
            "Invoice #{} untuk paket \"{}\". Nominal: Rp {}.",
            invoice.id, package.name, invoice.amount_idr
        ),
    })
}

#[cfg(test)]
mod tests {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use migate::{LoginBundle, PassTokenSession, SessionCipher};

    use super::*;
    use crate::state::test_support::TempDir;

    /// Unggah sesi dengan bearer token harus memakai baris user klien yang ada,
    /// bukan membuat user baru dari id internal.
    #[tokio::test]
    async fn session_upload_with_bearer_keeps_client_identity() {
        let db = crate::store::test_db().await;
        let user_id = db.create_client("klien@example.com", "hash").await.unwrap();
        let token = "token-uji";
        db.create_client_session(
            user_id,
            &crate::client_auth::hash_token(token),
            crate::store::now_ms() + crate::client_auth::SESSION_TTL_MS,
        )
        .await
        .unwrap();

        let key = crate::pairing::derive_key(token);
        let bundle = LoginBundle {
            session: PassTokenSession {
                user_id: "xiaomi-9".to_string(),
                pass_token: "pass".to_string(),
                device_id: "dev".to_string(),
            },
            service_cookies: std::collections::HashMap::new(),
            service_obtained_at_ms: 1,
            account_hint: None,
        };
        let payload = STANDARD.encode(SessionCipher::new(&key).encrypt(&bundle).unwrap());

        let temp = TempDir::new();
        let state = WebhookState {
            app: Arc::new(AppState::for_test(db.clone(), temp.path())),
            bot: Bot::new("123:test"),
        };
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, format!("Bearer {token}").parse().unwrap());

        let Json(response) = session_upload(
            State(state),
            headers,
            Json(SessionRequest {
                pair_id: String::new(),
                payload,
            }),
        )
        .await;
        assert!(response.ok, "{}", response.message);

        assert!(
            db.account_by_xiaomi_user_id(user_id, "xiaomi-9")
                .await
                .unwrap()
                .is_some()
        );
        assert_eq!(db.list_accounts(user_id).await.unwrap().len(), 1);
    }

    fn auth_headers(token: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(AUTHORIZATION, format!("Bearer {token}").parse().unwrap());
        headers
    }

    async fn client_fixture(label: &str) -> (crate::store::Db, i64, String, WebhookState, TempDir) {
        let db = crate::store::test_db().await;
        let user_id = db.create_client("klien@example.com", "hash").await.unwrap();
        let token = "token-kelola";
        db.create_client_session(
            user_id,
            &crate::client_auth::hash_token(token),
            crate::store::now_ms() + crate::client_auth::SESSION_TTL_MS,
        )
        .await
        .unwrap();
        db.add_account(user_id, label).await.unwrap();
        let temp = TempDir::new();
        let state = WebhookState {
            app: Arc::new(AppState::for_test(db.clone(), temp.path())),
            bot: Bot::new("123:test"),
        };
        (db, user_id, token.to_string(), state, temp)
    }

    #[tokio::test]
    async fn account_rename_and_remove_via_bearer() {
        let (db, user_id, token, state, _temp) = client_fixture("lama").await;

        let Json(response) = rename_account(
            State(state.clone()),
            auth_headers(&token),
            Json(AccountRenameRequest {
                label: "lama".into(),
                name: "baru".into(),
            }),
        )
        .await;
        assert!(response.ok, "{}", response.message);
        assert!(
            db.account_by_label(user_id, "baru")
                .await
                .unwrap()
                .is_some()
        );

        let Json(response) = remove_account(
            State(state.clone()),
            auth_headers(&token),
            Json(AccountRequest {
                label: "baru".into(),
            }),
        )
        .await;
        assert!(response.ok, "{}", response.message);
        assert!(
            db.account_by_label(user_id, "baru")
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn client_packages_lists_active_only_and_requires_auth() {
        let (db, _user_id, token, state, _temp) = client_fixture("utama").await;
        let active = db.add_credit_package("1-Credit", 1, 30_000).await.unwrap();
        let inactive = db.add_credit_package("Nonaktif", 5, 50_000).await.unwrap();
        db.set_package_active(inactive, false).await.unwrap();

        let Json(response) = list_client_packages(State(state.clone()), auth_headers(&token)).await;
        assert!(response.ok, "{}", response.message);
        assert_eq!(response.packages.len(), 1);
        assert_eq!(response.packages[0].id, active);
        assert_eq!(response.packages[0].price_idr, 30_000);

        let Json(denied) = list_client_packages(State(state), HeaderMap::new()).await;
        assert!(!denied.ok);
        assert!(denied.packages.is_empty());
    }

    #[tokio::test]
    async fn create_invoice_reports_missing_mockara_api_key() {
        let (db, _user_id, token, state, _temp) = client_fixture("utama").await;
        let package_id = db.add_credit_package("1-Credit", 1, 30_000).await.unwrap();

        // Klien tes memakai MockaraClient tanpa API key, jadi charge
        // tidak bisa dibuat; invoice tetap dibuat (idempoten per user+package).
        let Json(response) = create_mockara_invoice(
            State(state.clone()),
            auth_headers(&token),
            Json(CreateMockaraRequest { package_id }),
        )
        .await;
        assert!(!response.ok, "{}", response.message);
        assert!(
            response.message.contains("Gagal membuat charge Mockara"),
            " {}",
            response.message
        );
    }

    #[tokio::test]
    async fn buying_another_package_cancels_other_pending_invoices() {
        let (db, user_id, token, state, _temp) = client_fixture("utama").await;
        let first = db.add_credit_package("1-Credit", 1, 30_000).await.unwrap();
        let second = db.add_credit_package("5-Credit", 5, 50_000).await.unwrap();
        let pending_first = db
            .create_payment_invoice(user_id, first, 24 * 60 * 60 * 1000)
            .await
            .unwrap();
        db.set_payment_invoice_order(pending_first.id, "mw-test-first", "tx-test")
            .await
            .unwrap();

        // Klien tes belum punya API key gateway, tetapi pembatalan lokal tetap
        // harus terjadi sebelum pembuatan invoice paket baru.
        let Json(response) = create_mockara_invoice(
            State(state.clone()),
            auth_headers(&token),
            Json(CreateMockaraRequest { package_id: second }),
        )
        .await;
        assert!(!response.ok);
        assert!(
            db.payment_invoice_by_id(pending_first.id)
                .await
                .unwrap()
                .unwrap()
                .status
                == "expired"
        );
        let pending = db.pending_invoices_for_user(user_id).await.unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].package_id, second);
    }

    #[tokio::test]
    async fn buying_same_package_keeps_existing_pending_invoice() {
        let (db, user_id, token, state, _temp) = client_fixture("utama").await;
        let package = db.add_credit_package("1-Credit", 1, 30_000).await.unwrap();
        let pending = db
            .create_payment_invoice(user_id, package, 24 * 60 * 60 * 1000)
            .await
            .unwrap();

        let Json(response) = create_mockara_invoice(
            State(state.clone()),
            auth_headers(&token),
            Json(CreateMockaraRequest {
                package_id: package,
            }),
        )
        .await;
        assert!(!response.ok);
        assert!(
            db.payment_invoice_by_id(pending.id)
                .await
                .unwrap()
                .unwrap()
                .status
                == "pending"
        );
    }

    #[tokio::test]
    async fn pending_invoices_include_package_name() {
        let (db, user_id, token, state, _temp) = client_fixture("utama").await;
        let package = db
            .add_credit_package("Paket Hemat", 5, 50_000)
            .await
            .unwrap();
        db.create_payment_invoice(user_id, package, 24 * 60 * 60 * 1000)
            .await
            .unwrap();

        let Json(response) =
            list_pending_invoices(State(state.clone()), auth_headers(&token)).await;
        assert!(response.ok);
        assert_eq!(response.invoices.len(), 1);
        assert_eq!(response.invoices[0].package_name, "Paket Hemat");
    }

    #[tokio::test]
    async fn account_remove_is_refused_while_war_is_active() {
        let (db, user_id, token, state, _temp) = client_fixture("utama").await;
        let account = db
            .account_by_label(user_id, "utama")
            .await
            .unwrap()
            .unwrap();
        let run = db
            .upsert_war_run(account.id, "2026-12-18", 0, 1)
            .await
            .unwrap();
        db.grant(user_id, 1, "topup", "", "topup:1").await.unwrap();
        db.reserve_and_transition(run, user_id, 1).await.unwrap();

        let Json(response) = remove_account(
            State(state.clone()),
            auth_headers(&token),
            Json(AccountRequest {
                label: "utama".into(),
            }),
        )
        .await;
        assert!(!response.ok);
        assert!(
            db.account_by_label(user_id, "utama")
                .await
                .unwrap()
                .is_some()
        );
    }
}
