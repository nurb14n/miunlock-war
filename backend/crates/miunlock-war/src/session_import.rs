//! Impor sesi Mi dari payload terenkripsi.
//!
//! Dipakai bersama oleh bot (admin/pairing) dan API HTTP yang dipanggil APK.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use migate::LoginBundle;
use migate::SessionCipher;

use crate::state::AppState;
use crate::store::StoreError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionImport {
    Imported {
        label: String,
        service_token: bool,
    },
    InvalidPayload,
    CannotDecrypt,
    AccountNotFound {
        xiaomi_user_id: String,
    },
    AccountMismatch {
        label: String,
        existing: String,
        incoming: String,
    },
    AccountAlreadyLinked {
        xiaomi_user_id: String,
    },
    AccountLimit,
}

impl SessionImport {
    /// Pesan singkat untuk bot maupun klien HTTP.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::Imported {
                label,
                service_token,
            } => format!(
                "Sesi akun '{label}' berhasil disimpan.{}",
                if *service_token {
                    " Service token disimpan."
                } else {
                    " Service token tidak ada."
                }
            ),
            Self::InvalidPayload => "Payload sesi bukan base64 valid.".to_string(),
            Self::CannotDecrypt => {
                "Gagal mendekripsi sesi. Pastikan kode pairing benar.".to_string()
            }
            Self::AccountNotFound { xiaomi_user_id } => format!(
                "Tidak bisa menentukan akun untuk Xiaomi user ID {xiaomi_user_id}. \
                 Gunakan /pair <label> atau pastikan hanya ada satu akun yang belum tertaut."
            ),
            Self::AccountMismatch {
                label,
                existing,
                incoming,
            } => format!(
                "Akun '{label}' sudah tertaut ke Xiaomi user ID {existing}, bukan {incoming}."
            ),
            Self::AccountAlreadyLinked { xiaomi_user_id } => {
                format!("Xiaomi user ID {xiaomi_user_id} sudah tertaut ke akun lain.")
            }
            Self::AccountLimit => "Batas jumlah akun tercapai. Hubungi admin.".to_string(),
        }
    }
}

/// Dekripsi payload dan simpan sesi ke akun milik user tersebut.
pub async fn import_session(
    state: &AppState,
    key: &[u8; 32],
    tg_user_id: i64,
    account_id: Option<i64>,
    payload: &str,
) -> Result<SessionImport, StoreError> {
    let Ok(bytes) = STANDARD.decode(payload) else {
        return Ok(SessionImport::InvalidPayload);
    };
    let Ok(bundle) = SessionCipher::new(key).decrypt::<LoginBundle>(&bytes) else {
        return Ok(SessionImport::CannotDecrypt);
    };
    let session = bundle.session.clone();

    // Username kosong tidak menimpa username Telegram yang sudah ada.
    let user_id = state.db.upsert_user(tg_user_id, "").await?;

    let account = if let Some(account_id) = account_id {
        state.db.account_by_id_for_user(account_id, user_id).await?
    } else if let Some(account) = state
        .db
        .account_by_xiaomi_user_id(user_id, &session.user_id)
        .await?
    {
        Some(account)
    } else {
        let unlinked = state.db.unlinked_accounts(user_id).await?;
        if unlinked.len() == 1 {
            unlinked.into_iter().next()
        } else {
            None
        }
    };

    // Label otomatis dari HP: email/nomor HP/ID yang dipakai login Mi.
    let fallback: String = format!("mi-{}", session.user_id).chars().take(32).collect();
    let hint_label: Option<String> = bundle
        .account_hint
        .as_deref()
        .map(str::trim)
        .filter(|hint| !hint.is_empty())
        .map(|hint| hint.chars().take(32).collect());

    let account = match account {
        Some(account) => account,
        None => {
            // Klien aplikasi tidak perlu /add: buat akun otomatis.
            let count = state.db.count_accounts(user_id).await?;
            if count >= i64::from(state.config.limits.max_accounts_per_user) {
                return Ok(SessionImport::AccountLimit);
            }
            let preferred = hint_label.clone().unwrap_or_else(|| fallback.clone());
            // Jangan menempel ke akun lain yang kebetulan berlabel sama.
            let label = match state.db.account_by_label(user_id, &preferred).await? {
                Some(existing)
                    if existing.xiaomi_user_id.is_some()
                        && existing.xiaomi_user_id.as_deref() != Some(session.user_id.as_str()) =>
                {
                    fallback
                }
                _ => preferred,
            };
            match state.db.account_by_label(user_id, &label).await? {
                Some(account) => account,
                None => {
                    let id = state.db.add_account(user_id, &label).await?;
                    match state.db.account_by_id(id).await? {
                        Some(account) => account,
                        None => {
                            return Ok(SessionImport::AccountNotFound {
                                xiaomi_user_id: session.user_id,
                            });
                        }
                    }
                }
            }
        }
    };

    if let Some(existing) = &account.xiaomi_user_id {
        if existing != &session.user_id {
            return Ok(SessionImport::AccountMismatch {
                label: account.label,
                existing: existing.clone(),
                incoming: session.user_id,
            });
        }
    }

    // Label mengikuti identitas Mi terbaru (email/HP/ID), kecuali bentrok.
    let mut account = account;
    if let Some(preferred) = &hint_label {
        if &account.label != preferred {
            match state
                .db
                .rename_account(user_id, &account.label, preferred)
                .await
            {
                Ok(true) => account.label = preferred.clone(),
                Ok(false) => {}
                Err(StoreError::DuplicateLabel) => {}
                Err(error) => return Err(error),
            }
        }
    }

    if let Err(error) = state
        .db
        .set_account_identity(account.id, &session.user_id, &session.device_id)
        .await
    {
        if crate::store::is_unique_violation(&error) {
            return Ok(SessionImport::AccountAlreadyLinked {
                xiaomi_user_id: session.user_id,
            });
        }
        return Err(error.into());
    }

    state.sessions.save(&account.id.to_string(), &session)?;
    let service_token = if let Some(token) = bundle.service_token() {
        state
            .sessions
            .save_service_token(&account.id.to_string(), &token)?;
        true
    } else {
        false
    };

    Ok(SessionImport::Imported {
        label: account.label,
        service_token,
    })
}

#[cfg(test)]
mod tests {
    use migate::PassTokenSession;

    use super::*;
    use crate::state::test_support::TempDir;

    fn bundle() -> LoginBundle {
        LoginBundle {
            session: PassTokenSession {
                user_id: "xiaomi-1".to_string(),
                pass_token: "pass".to_string(),
                device_id: "dev".to_string(),
            },
            service_cookies: std::collections::HashMap::from([(
                "new_bbs_serviceToken".to_string(),
                "svc".to_string(),
            )]),
            service_obtained_at_ms: 1,
            account_hint: None,
        }
    }

    #[tokio::test]
    async fn imports_bundle_into_bound_account() {
        let db = crate::store::test_db().await;
        let user = crate::store::test_user(&db, 42).await;
        let account = db.add_account(user, "utama").await.unwrap();
        let temp = TempDir::new();
        let state = AppState::for_test(db.clone(), temp.path());

        let key = [9u8; 32];
        let payload = STANDARD.encode(SessionCipher::new(&key).encrypt(&bundle()).unwrap());

        let outcome = import_session(&state, &key, 42, Some(account), &payload)
            .await
            .unwrap();
        assert_eq!(
            outcome,
            SessionImport::Imported {
                label: "utama".to_string(),
                service_token: true
            }
        );

        let stored = db.account_by_id(account).await.unwrap().unwrap();
        assert_eq!(stored.xiaomi_user_id.as_deref(), Some("xiaomi-1"));
        let session = state.sessions.load(&account.to_string()).unwrap().unwrap();
        assert_eq!(session.user_id, "xiaomi-1");
        assert!(
            state
                .sessions
                .load_service_token(&account.to_string())
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test]
    async fn rejects_invalid_payload_and_wrong_key() {
        let db = crate::store::test_db().await;
        let user = crate::store::test_user(&db, 42).await;
        let account = db.add_account(user, "utama").await.unwrap();
        let temp = TempDir::new();
        let state = AppState::for_test(db, temp.path());

        assert_eq!(
            import_session(&state, &[9u8; 32], 42, Some(account), "!!!")
                .await
                .unwrap(),
            SessionImport::InvalidPayload
        );

        let encrypted = SessionCipher::new(&[1u8; 32]).encrypt(&bundle()).unwrap();
        assert_eq!(
            import_session(
                &state,
                &[9u8; 32],
                42,
                Some(account),
                &STANDARD.encode(encrypted),
            )
            .await
            .unwrap(),
            SessionImport::CannotDecrypt
        );
    }

    #[tokio::test]
    async fn uses_account_hint_as_auto_label_with_fallback() {
        let db = crate::store::test_db().await;
        let user = crate::store::test_user(&db, 42).await;
        let temp = TempDir::new();
        let state = AppState::for_test(db.clone(), temp.path());
        let key = [3u8; 32];

        let mut first = bundle();
        first.account_hint = Some("user@example.com".to_string());
        let payload = STANDARD.encode(SessionCipher::new(&key).encrypt(&first).unwrap());
        let outcome = import_session(&state, &key, 42, None, &payload)
            .await
            .unwrap();
        assert!(matches!(outcome, SessionImport::Imported { .. }));
        assert!(
            db.account_by_label(user, "user@example.com")
                .await
                .unwrap()
                .is_some()
        );

        // Hint yang sudah dipakai akun Mi lain jatuh ke label mi-<id>.
        let mut other = bundle();
        other.session.user_id = "xiaomi-2".to_string();
        other.account_hint = Some("user@example.com".to_string());
        let payload = STANDARD.encode(SessionCipher::new(&key).encrypt(&other).unwrap());
        let outcome = import_session(&state, &key, 42, None, &payload)
            .await
            .unwrap();
        assert!(matches!(outcome, SessionImport::Imported { .. }));
        assert!(
            db.account_by_label(user, "mi-xiaomi-2")
                .await
                .unwrap()
                .is_some()
        );

        // Hint kosong juga jatuh ke label mi-<id>.
        let mut third = bundle();
        third.session.user_id = "xiaomi-3".to_string();
        third.account_hint = Some("   ".to_string());
        let payload = STANDARD.encode(SessionCipher::new(&key).encrypt(&third).unwrap());
        let outcome = import_session(&state, &key, 42, None, &payload)
            .await
            .unwrap();
        assert!(matches!(outcome, SessionImport::Imported { .. }));
        assert!(
            db.account_by_label(user, "mi-xiaomi-3")
                .await
                .unwrap()
                .is_some()
        );

        // Kirim ulang akun lama dengan hint berbeda: label ikut diperbarui.
        let mut renamed = bundle();
        renamed.account_hint = Some("baru@example.com".to_string());
        let payload = STANDARD.encode(SessionCipher::new(&key).encrypt(&renamed).unwrap());
        let outcome = import_session(&state, &key, 42, None, &payload)
            .await
            .unwrap();
        assert!(matches!(outcome, SessionImport::Imported { .. }));
        assert!(
            db.account_by_label(user, "baru@example.com")
                .await
                .unwrap()
                .is_some()
        );
        assert!(
            db.account_by_label(user, "user@example.com")
                .await
                .unwrap()
                .is_none()
        );
    }
}
