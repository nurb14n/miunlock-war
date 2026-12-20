//! Pantau rilis APK Android di GitHub dan umumkan ke channel Telegram.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use serde_json::Value;
use teloxide::prelude::*;
use teloxide::types::{ParseMode, Recipient};

use crate::bot::views::escape_html;
use crate::state::AppState;

/// Jeda antar pemeriksaan rilis.
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
/// Berkas penanda rilis terakhir yang sudah diumumkan (di data dir).
const STATE_FILE: &str = "release-notified.txt";

/// Jalankan pemantau rilis di latar belakang. Tidak pernah menghentikan bot:
/// error hanya dicatat lalu dicoba lagi pada interval berikutnya.
pub async fn run(state: Arc<AppState>, bot: Bot) {
    let repo = state.config.notify.release_repo.trim().to_string();
    if repo.is_empty() {
        return;
    }
    let Some(target) =
        crate::war::scheduler::parse_notify_target(&state.config.notify.telegram_channel)
    else {
        return;
    };
    loop {
        match check_once(&state, &bot, &target, &repo).await {
            Ok(Some(tag)) => tracing::info!("rilis APK diumumkan: {tag}"),
            Ok(None) => {}
            Err(error) => tracing::warn!("cek rilis APK gagal: {error:#}"),
        }
        tokio::time::sleep(CHECK_INTERVAL).await;
    }
}

async fn check_once(
    state: &AppState,
    bot: &Bot,
    target: &Recipient,
    repo: &str,
) -> Result<Option<String>> {
    let client = crate::http::build_client(None)?;
    let response = client
        .get(format!(
            "https://api.github.com/repos/{repo}/releases?per_page=30"
        ))
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "miunlock-war")
        .send()
        .await
        .context("request GitHub")?;
    if !response.status().is_success() {
        anyhow::bail!("GitHub HTTP {}", response.status());
    }
    let releases: Value = response.json().await.context("membaca JSON GitHub")?;
    let Some((tag, url)) = latest_android_release(&releases) else {
        return Ok(None);
    };

    let path = PathBuf::from(&state.config.storage.data_dir).join(STATE_FILE);
    let previous = tokio::fs::read_to_string(&path)
        .await
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    match previous.as_deref() {
        Some(last) if last == tag => return Ok(None),
        // Baseline pertama: simpan tanpa mengumumkan rilis yang sudah ada.
        None => {
            tokio::fs::write(&path, &tag)
                .await
                .context("menulis penanda rilis")?;
            return Ok(None);
        }
        _ => {}
    }

    let text = format!(
        "📱 <b>APK Miunlock War baru</b>\nVersi {}\n{}",
        escape_html(&tag),
        escape_html(&url)
    );
    bot.send_message(target.clone(), text)
        .parse_mode(ParseMode::Html)
        .await
        .context("mengirim pengumuman rilis")?;
    tokio::fs::write(&path, &tag)
        .await
        .context("menulis penanda rilis")?;
    Ok(Some(tag))
}

/// Rilis Android terbaru (tag `android/v*`, bukan draft/prerelease) dari JSON
/// daftar rilis GitHub, sebagai `(tag, url)`.
#[must_use]
pub fn latest_android_release(releases: &Value) -> Option<(String, String)> {
    releases
        .as_array()?
        .iter()
        .filter(|item| !item.get("draft").and_then(Value::as_bool).unwrap_or(false))
        .filter(|item| {
            !item
                .get("prerelease")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        })
        .filter_map(|item| {
            let tag = item.get("tag_name").and_then(Value::as_str)?;
            if !tag.starts_with("android/v") {
                return None;
            }
            let url = item
                .get("html_url")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let published = item
                .get("published_at")
                .and_then(Value::as_str)
                .unwrap_or_default();
            Some((published.to_string(), tag.to_string(), url.to_string()))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, tag, url)| (tag, url))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn picks_latest_android_release() {
        let releases = json!([
            {"tag_name": "android/v0.3.1", "html_url": "u1", "published_at": "2026-12-20T02:00:00Z", "draft": false, "prerelease": false},
            {"tag_name": "android/v0.3.2", "html_url": "u2", "published_at": "2026-12-21T02:00:00Z", "draft": false, "prerelease": false},
            {"tag_name": "android-latest", "html_url": "u3", "published_at": "2026-12-22T02:00:00Z", "draft": false, "prerelease": true},
            {"tag_name": "android/v9.9.9", "html_url": "u4", "published_at": "2026-12-23T02:00:00Z", "draft": true, "prerelease": false},
            {"tag_name": "v1.5.4", "html_url": "u5", "published_at": "2026-12-24T02:00:00Z", "draft": false, "prerelease": false}
        ]);
        assert_eq!(
            latest_android_release(&releases),
            Some(("android/v0.3.2".to_string(), "u2".to_string()))
        );
    }

    #[test]
    fn empty_or_malformed_release_list_is_ignored() {
        assert_eq!(latest_android_release(&json!([])), None);
        assert_eq!(latest_android_release(&json!({})), None);
        assert_eq!(latest_android_release(&json!([{"tag_name": "main"}])), None);
    }
}
