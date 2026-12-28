//! Handler perintah. Logika berat ada di `miunlock-war-core` dan `store`.

use std::sync::Arc;

use miunlock_war_core::time::format_gmt8;
use teloxide::prelude::*;
use teloxide::types::{CallbackQuery, ParseMode};

use crate::bot::Command;
use crate::bot::views::{self, View};
use crate::state::AppState;
use crate::store::StoreError;

type HandlerResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;

const SESSION_PREFIX: &str = "MISESSION:";

fn sender_id(msg: &Message) -> Option<i64> {
    msg.from
        .as_ref()
        .and_then(|from| i64::try_from(from.id.0).ok())
}

fn is_admin(state: &AppState, tg_id: i64) -> bool {
    state.config.security.admin_user_ids.contains(&tg_id)
}

async fn upsert_user(state: &AppState, msg: &Message, tg_id: i64) -> Result<i64, sqlx::Error> {
    let username = msg
        .from
        .as_ref()
        .and_then(|from| from.username.as_deref())
        .unwrap_or("");
    state.db.upsert_user(tg_id, username).await
}

async fn send_view(bot: &Bot, chat_id: ChatId, view: View) -> HandlerResult {
    bot.send_message(chat_id, view.text)
        .parse_mode(ParseMode::Html)
        .reply_markup(view.markup)
        .await?;
    Ok(())
}

async fn edit_view(bot: &Bot, query: &CallbackQuery, view: View) -> HandlerResult {
    if let Some(message) = &query.message {
        let _ = bot
            .edit_message_text(message.chat().id, message.id(), view.text)
            .parse_mode(ParseMode::Html)
            .reply_markup(view.markup)
            .await;
    }
    Ok(())
}

pub async fn handle_command(
    bot: Bot,
    msg: Message,
    cmd: Command,
    state: Arc<AppState>,
) -> HandlerResult {
    if !msg.chat.is_private() {
        bot.send_message(msg.chat.id, "Gunakan bot ini di chat pribadi.")
            .await?;
        return Ok(());
    }
    let Some(tg_id) = sender_id(&msg) else {
        bot.send_message(msg.chat.id, "Pengirim tidak dikenali.")
            .await?;
        return Ok(());
    };
    if !is_admin(&state, tg_id) {
        bot.send_message(msg.chat.id, "Akses ditolak.").await?;
        return Ok(());
    }

    let user_id = upsert_user(&state, &msg, tg_id).await?;

    match cmd {
        Command::Start => {
            send_view(&bot, msg.chat.id, views::main_menu()).await?;
        }
        Command::Help => {
            send_view(&bot, msg.chat.id, views::help()).await?;
        }
        Command::Packages => {
            if !is_admin(&state, tg_id) {
                bot.send_message(msg.chat.id, "Hanya admin.").await?;
            } else {
                let packages = state.db.list_all_packages().await?;
                send_view(&bot, msg.chat.id, views::packages(&packages)).await?;
            }
        }
        Command::PackageAdd {
            name,
            credits,
            price_idr,
        } => {
            if !is_admin(&state, tg_id) {
                bot.send_message(msg.chat.id, "Hanya admin.").await?;
            } else if name.trim().is_empty() || name.chars().count() > 32 {
                bot.send_message(msg.chat.id, "Nama paket harus 1-32 karakter.")
                    .await?;
            } else {
                match state
                    .db
                    .add_credit_package(name.trim(), credits, price_idr)
                    .await
                {
                    Ok(id) => {
                        bot.send_message(msg.chat.id, format!("Paket #{id} ditambahkan."))
                            .await?;
                    }
                    Err(StoreError::InvalidAmount) => {
                        bot.send_message(msg.chat.id, "Credit dan harga harus lebih dari 0.")
                            .await?;
                    }
                    Err(error) => return Err(error.into()),
                }
            }
        }
        Command::PackageDisable(id) => {
            if !is_admin(&state, tg_id) {
                bot.send_message(msg.chat.id, "Hanya admin.").await?;
            } else if state.db.set_package_active(id, false).await? {
                bot.send_message(msg.chat.id, format!("Paket #{id} dinonaktifkan."))
                    .await?;
            } else {
                bot.send_message(msg.chat.id, "Paket tidak ditemukan.")
                    .await?;
            }
        }
        Command::PackagePrice { id, price_idr } => {
            if !is_admin(&state, tg_id) {
                bot.send_message(msg.chat.id, "Hanya admin.").await?;
            } else if price_idr <= 0 {
                bot.send_message(msg.chat.id, "Harga harus lebih dari 0.")
                    .await?;
            } else {
                match state.db.set_package_price(id, price_idr).await {
                    Ok(true) => {
                        bot.send_message(
                            msg.chat.id,
                            format!(
                                "Harga paket #{id} diubah ke {}.",
                                views::format_rupiah(price_idr)
                            ),
                        )
                        .await?;
                    }
                    Ok(false) => {
                        bot.send_message(msg.chat.id, "Paket tidak ditemukan.")
                            .await?;
                    }
                    Err(error) => return Err(error.into()),
                }
            }
        }
        Command::Pair(label) => {
            let account = if label.trim().is_empty() {
                None
            } else {
                match state.db.account_by_label(user_id, label.trim()).await? {
                    Some(account) => Some(account),
                    None => {
                        bot.send_message(msg.chat.id, "Akun tidak ditemukan.")
                            .await?;
                        return Ok(());
                    }
                }
            };
            let label = account.as_ref().map(|account| account.label.clone());
            let account_id = account.map(|account| account.id);
            let (_, code) = state.pairings.create(tg_id, account_id);
            send_view(&bot, msg.chat.id, views::pairing(label.as_deref(), &code)).await?;
        }
        Command::Proxy { id, url } => {
            if !is_admin(&state, tg_id) {
                bot.send_message(msg.chat.id, "Hanya admin yang bisa mengatur proxy.")
                    .await?;
            } else if let Some(account) = state.db.account_by_id(id).await? {
                match crate::http::build_client(Some(url.trim())) {
                    Ok(_) => {
                        state.db.set_account_proxy(id, url.trim()).await?;
                        bot.send_message(
                            msg.chat.id,
                            format!(
                                "Proxy akun #{} ({}) diset ke {}.",
                                account.id,
                                account.label,
                                crate::http::mask_proxy(url.trim())
                            ),
                        )
                        .await?;
                    }
                    Err(error) => {
                        bot.send_message(msg.chat.id, format!("Proxy tidak valid: {error}"))
                            .await?;
                    }
                }
            } else {
                bot.send_message(msg.chat.id, "Akun tidak ditemukan.")
                    .await?;
            }
        }
        Command::ProxyClear(id) => {
            if !is_admin(&state, tg_id) {
                bot.send_message(msg.chat.id, "Hanya admin yang bisa mengatur proxy.")
                    .await?;
            } else if let Some(account) = state.db.account_by_id(id).await? {
                state.db.set_account_proxy(id, "").await?;
                bot.send_message(
                    msg.chat.id,
                    format!("Proxy akun #{} ({}) dihapus.", account.id, account.label),
                )
                .await?;
            } else {
                bot.send_message(msg.chat.id, "Akun tidak ditemukan.")
                    .await?;
            }
        }
        Command::ClientInfo(email) => {
            let email = crate::client_auth::normalize_email(&email);
            if !is_admin(&state, tg_id) {
                bot.send_message(msg.chat.id, "Hanya admin.").await?;
            } else if let Some(target) = state.db.client_user_id_by_email(&email).await? {
                let accounts = state.db.list_accounts(target).await?;
                let credits = state.db.balance(target).await?;
                let mut text = format!("Klien {email}\nCredit: {credits}");
                if accounts.is_empty() {
                    text.push_str("\nBelum ada akun.");
                }
                for account in accounts {
                    text.push_str(&format!(
                        "\n#{} {} - {}",
                        account.id,
                        account.label,
                        account.xiaomi_user_id.as_deref().unwrap_or("belum tertaut")
                    ));
                }
                bot.send_message(msg.chat.id, text).await?;
            } else {
                bot.send_message(msg.chat.id, "Klien tidak ditemukan.")
                    .await?;
            }
        }
        Command::GrantClient { code, credits } => {
            let email = crate::client_auth::normalize_email(&code);
            if !is_admin(&state, tg_id) {
                bot.send_message(msg.chat.id, "Hanya admin.").await?;
            } else if credits <= 0 {
                bot.send_message(msg.chat.id, "Jumlah credit harus lebih dari 0.")
                    .await?;
            } else if let Some(target) = state.db.client_user_id_by_email(&email).await? {
                let key = format!("admin-grant-client:{}:{}:{email}", msg.chat.id, msg.id);
                state
                    .db
                    .grant(
                        target,
                        credits,
                        "admin_grant",
                        &format!("client:{email}"),
                        &key,
                    )
                    .await?;
                let balance = state.db.balance(target).await?;
                bot.send_message(
                    msg.chat.id,
                    format!("{credits} credit dikirim ke klien {email}. Saldo: {balance}"),
                )
                .await?;
            } else {
                bot.send_message(
                    msg.chat.id,
                    "Klien tidak ditemukan. Klien harus mendaftar di aplikasi dulu.",
                )
                .await?;
            }
        }
        Command::WarClient { code, label } => {
            let email = crate::client_auth::normalize_email(&code);
            if !is_admin(&state, tg_id) {
                bot.send_message(msg.chat.id, "Hanya admin.").await?;
            } else if let Some(target) = state.db.client_user_id_by_email(&email).await? {
                if let Some(account) = state.db.account_by_label(target, label.trim()).await? {
                    let active = state.db.count_active_war_runs(target).await?;
                    if active >= i64::from(state.config.limits.max_concurrent_wars) {
                        bot.send_message(msg.chat.id, "Batas war aktif klien tercapai.")
                            .await?;
                    } else {
                        match crate::war::scheduler::schedule(
                            bot.clone(),
                            msg.chat.id,
                            Arc::clone(&state),
                            account,
                            target,
                        )
                        .await
                        {
                            Ok((_, midnight_ms)) => {
                                bot.send_message(
                                    msg.chat.id,
                                    format!(
                                        "War klien dijadwalkan pada {}.",
                                        format_gmt8(midnight_ms)
                                    ),
                                )
                                .await?;
                            }
                            Err(error) => {
                                bot.send_message(
                                    msg.chat.id,
                                    format!("Gagal menjadwalkan war klien: {error}"),
                                )
                                .await?;
                            }
                        }
                    }
                } else {
                    bot.send_message(msg.chat.id, "Akun klien tidak ditemukan.")
                        .await?;
                }
            } else {
                bot.send_message(msg.chat.id, "Klien tidak ditemukan.")
                    .await?;
            }
        }
        Command::Grant { tg_id, credits } => {
            if !is_admin(&state, tg_id) {
                bot.send_message(msg.chat.id, "Hanya admin yang bisa memakai /grant.")
                    .await?;
            } else if credits <= 0 {
                bot.send_message(msg.chat.id, "Jumlah credit harus lebih dari 0.")
                    .await?;
            } else {
                let target = state.db.upsert_user(tg_id, "").await?;
                let key = format!("admin-grant:{}:{}:{tg_id}", msg.chat.id, msg.id);
                state
                    .db
                    .grant(
                        target,
                        credits,
                        "admin_grant",
                        &format!("admin:{tg_id}"),
                        &key,
                    )
                    .await?;
                let balance = state.db.balance(target).await?;
                bot.send_message(
                    msg.chat.id,
                    format!("{credits} credit dikirim ke {tg_id}. Saldo target: {balance}"),
                )
                .await?;
            }
        }
    }
    Ok(())
}

pub async fn handle_plain(bot: Bot, msg: Message, state: Arc<AppState>) -> HandlerResult {
    if !msg.chat.is_private() {
        return Ok(());
    }
    let Some(tg_id) = sender_id(&msg) else {
        return Ok(());
    };
    if !is_admin(&state, tg_id) {
        return Ok(());
    }
    let Some(text) = msg.text() else {
        return Ok(());
    };

    if let Some((pair_id, payload)) = parse_session_upload(text) {
        handle_session_upload(&bot, &msg, &state, pair_id, payload).await?;
    } else {
        bot.send_message(msg.chat.id, "Gunakan /help untuk daftar perintah.")
            .await?;
    }
    Ok(())
}

fn parse_session_upload(text: &str) -> Option<(&str, &str)> {
    let rest = text.strip_prefix(SESSION_PREFIX)?;
    let (pair_id, payload) = rest.split_once(':')?;
    if pair_id.is_empty() || payload.is_empty() {
        return None;
    }
    Some((pair_id, payload))
}

async fn handle_session_upload(
    bot: &Bot,
    msg: &Message,
    state: &AppState,
    pair_id: &str,
    payload: &str,
) -> HandlerResult {
    let Some(tg_id) = sender_id(msg) else {
        bot.send_message(msg.chat.id, "Pengirim tidak dikenali.")
            .await?;
        return Ok(());
    };
    if !is_admin(state, tg_id) {
        bot.send_message(msg.chat.id, "Akses ditolak.").await?;
        return Ok(());
    }

    let Some(pairing) = state.pairings.lookup(pair_id, tg_id) else {
        bot.send_message(
            msg.chat.id,
            "Kode pairing tidak valid atau kedaluwarsa. Jalankan /pair lagi.",
        )
        .await?;
        return Ok(());
    };

    let outcome = crate::session_import::import_session(
        state,
        &pairing.key,
        pairing.tg_user_id,
        pairing.account_id,
        payload,
    )
    .await?;
    match outcome {
        crate::session_import::SessionImport::Imported {
            label,
            service_token,
        } => {
            state.pairings.remove(pair_id);
            send_view(
                bot,
                msg.chat.id,
                views::import_success(&label, service_token),
            )
            .await?;
        }
        other => {
            bot.send_message(msg.chat.id, other.message()).await?;
        }
    }
    Ok(())
}

pub async fn handle_callback(
    bot: Bot,
    query: CallbackQuery,
    state: Arc<AppState>,
) -> HandlerResult {
    let _ = bot.answer_callback_query(query.id.clone()).await;

    let Some(message) = query.message.as_ref() else {
        return Ok(());
    };
    if !message.chat().is_private() {
        return Ok(());
    }
    let Ok(tg_id) = i64::try_from(query.from.id.0) else {
        return Ok(());
    };
    if !is_admin(&state, tg_id) {
        return Ok(());
    }
    let user_id = state
        .db
        .upsert_user(tg_id, query.from.username.as_deref().unwrap_or(""))
        .await?;
    let admin = is_admin(&state, tg_id);
    let data = query.data.as_deref().unwrap_or("");

    match data {
        "menu:main" => {
            edit_view(&bot, &query, views::main_menu()).await?;
        }
        "menu:help" => edit_view(&bot, &query, views::help()).await?,
        "admin:packages" if admin => {
            let packages = state.db.list_all_packages().await?;
            edit_view(&bot, &query, views::packages(&packages)).await?;
        }
        _ => {
            if let Some(raw) = data.strip_prefix("pair:") {
                if let Ok(id) = raw.parse::<i64>() {
                    if let Some(account) = state.db.account_by_id_for_user(id, user_id).await? {
                        let (_, code) = state.pairings.create(tg_id, Some(account.id));
                        edit_view(&bot, &query, views::pairing(Some(&account.label), &code))
                            .await?;
                    }
                }
            } else {
                edit_view(&bot, &query, views::notice("Aksi tidak dikenal.")).await?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_session_upload() {
        assert_eq!(
            parse_session_upload("MISESSION:ABC123:AAAA"),
            Some(("ABC123", "AAAA"))
        );
        assert_eq!(parse_session_upload("MISESSION:ABC123:"), None);
        assert_eq!(parse_session_upload("MISESSION::AAAA"), None);
        assert_eq!(parse_session_upload("halo"), None);
        assert_eq!(parse_session_upload("MISESSION:ABC123"), None);
    }
}
