//! Tampilan pesan bot: teks HTML + inline keyboard.
//!
//! Gaya mengikuti bot Mockara: `parse_mode=HTML`, escape `& < >`, dan tombol
//! callback pendek. Bot kini hanya melayani admin.

use teloxide::types::{CopyTextButton, InlineKeyboardButton, InlineKeyboardMarkup};

use crate::store::packages::CreditPackage;

#[derive(Debug, Clone)]
pub struct View {
    pub text: String,
    pub markup: InlineKeyboardMarkup,
}

impl View {
    fn new(text: impl Into<String>, rows: Vec<Vec<InlineKeyboardButton>>) -> Self {
        Self {
            text: text.into(),
            markup: InlineKeyboardMarkup::new(rows),
        }
    }
}

fn button(text: impl Into<String>, data: impl Into<String>) -> InlineKeyboardButton {
    InlineKeyboardButton::callback(text, data)
}

fn back_to_main() -> Vec<InlineKeyboardButton> {
    vec![button("⬅️ Menu", "menu:main")]
}

/// Escape `&`, `<`, `>` untuk parse_mode HTML Telegram.
#[must_use]
pub fn escape_html(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Format ribuan rupiah: `30000` -> `Rp30.000`.
#[must_use]
pub fn format_rupiah(value: i64) -> String {
    let negative = value < 0;
    let digits = value.unsigned_abs().to_string();
    let mut out = String::new();
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push('.');
        }
        out.push(ch);
    }
    if negative {
        format!("Rp-{out}")
    } else {
        format!("Rp{out}")
    }
}

pub fn main_menu() -> View {
    View::new(
        "<b>Mi Unlock War · Admin</b>\n\nPilih menu:",
        vec![vec![
            button("📦 Paket Credit", "admin:packages"),
            button("❓ Bantuan", "menu:help"),
        ]],
    )
}

pub fn pairing(label: Option<&str>, code: &str) -> View {
    let title = match label {
        Some(label) => format!("Pairing untuk '{}'", escape_html(label)),
        None => "Pairing akun".to_string(),
    };
    View::new(
        format!(
            "<b>{title}</b>\n\nKode (berlaku 10 menit):\n<code>{}</code>\n\n\
             Masukkan kode ini di aplikasi hanya jika diminta.",
            escape_html(code)
        ),
        vec![
            vec![InlineKeyboardButton::copy_text_button(
                "📋 Salin kode",
                CopyTextButton {
                    text: code.to_string(),
                },
            )],
            back_to_main(),
        ],
    )
}

pub fn import_success(label: &str, service_token: bool) -> View {
    let token_line = if service_token {
        "Service token disimpan."
    } else {
        "Service token tidak ada; login ulang lewat APK saat diperlukan."
    };
    View::new(
        format!(
            "<b>Sesi akun '{}' berhasil disimpan.</b>\n{token_line}",
            escape_html(label)
        ),
        vec![back_to_main()],
    )
}

pub fn help() -> View {
    View::new(
        "<b>Bantuan Admin</b>\n\n\
         /start - menu admin\n\
         /clientinfo &lt;email&gt; - info klien aplikasi\n\
         /grantclient &lt;email&gt; &lt;jumlah&gt; - beri credit klien\n\
         /warclient &lt;email&gt; &lt;label&gt; - jadwalkan war klien\n\
         /grant &lt;tg_id&gt; &lt;jumlah&gt; - beri credit user Telegram\n\
         /pair &lt;label&gt; - kode pairing sesi APK\n\
         /proxy &lt;id_akun&gt; &lt;url&gt; - set proxy akun\n\
         /proxyclear &lt;id_akun&gt; - hapus proxy akun\n\
         /packages - semua paket credit\n\
         /packageadd &lt;nama&gt; &lt;credit&gt; &lt;harga&gt;\n\
         /packagedisable &lt;id&gt;\n\
         /packageprice &lt;id&gt; &lt;harga&gt; - ubah harga paket",
        vec![back_to_main()],
    )
}

pub fn packages(packages: &[CreditPackage]) -> View {
    let mut text = String::from("<b>Paket Credit</b>");
    if packages.is_empty() {
        text.push_str("\n\nBelum ada paket.");
    }
    for package in packages {
        text.push_str(&format!(
            "\n\n#{} <b>{}</b>\n{} credit · {} · {}",
            package.id,
            escape_html(&package.name),
            package.credits,
            format_rupiah(package.price_idr),
            if package.active { "aktif" } else { "nonaktif" }
        ));
    }
    View::new(text, vec![back_to_main()])
}

pub fn notice(text: impl Into<String>) -> View {
    View::new(text, vec![back_to_main()])
}

/// Kartu hasil war yang dikirim scheduler.
pub fn war_result(label: &str, success: bool, message: &str, details: &[String]) -> View {
    let icon = if success { "✅" } else { "❌" };
    let mut text = format!(
        "{icon} <b>War akun '{}'</b>\n{}",
        escape_html(label),
        escape_html(message)
    );
    for line in details {
        text.push_str("\n<i>");
        text.push_str(&escape_html(line));
        text.push_str("</i>");
    }
    View::new(text, vec![back_to_main()])
}

/// Ringkasan hasil war untuk channel publik: identitas akun disamarkan dan
/// tanpa detail teknis maupun tombol menu.
pub fn war_channel_result(
    war_date: &str,
    status: &str,
    reason: &str,
    account: Option<&str>,
) -> View {
    let icon = match status {
        "success" => "✅",
        "failed" => "❌",
        _ => "⏳",
    };
    let mut text = format!("{icon} <b>War Mi Unlock · {}</b>", escape_html(war_date));
    if let Some(account) = account {
        text.push_str(&format!("\n👤 {}", escape_html(&mask_identity(account))));
    }
    text.push('\n');
    text.push_str(&escape_html(reason));
    View::new(text, Vec::new())
}

/// Konfirmasi jadwal war untuk channel publik (identitas disamarkan).
pub fn war_channel_scheduled(war_date: &str, account: &str) -> View {
    View::new(
        format!(
            "🗓 <b>War Mi Unlock dijadwalkan · {}</b>\n👤 {}\nCredit ditahan; hasil dikirim setelah war.",
            escape_html(war_date),
            escape_html(&mask_identity(account))
        ),
        Vec::new(),
    )
}

/// Samarkan identitas akun: email -> `wid*****@gmail.com`, nomor/ID ->
/// `12******90`. Beberapa bagian dipisah `/` disamarkan satu per satu.
#[must_use]
pub fn mask_identity(raw: &str) -> String {
    raw.split('/')
        .map(|part| mask_part(part.trim()))
        .collect::<Vec<_>>()
        .join("/")
}

fn mask_part(part: &str) -> String {
    if part.is_empty() {
        return String::new();
    }
    if let Some((local, domain)) = part.split_once('@') {
        let keep: String = local.chars().take(3).collect();
        return format!("{keep}*****@{domain}");
    }
    let chars: Vec<char> = part.chars().collect();
    if chars.len() <= 4 {
        return "*".repeat(chars.len());
    }
    let first: String = chars.iter().take(2).collect();
    let last: String = chars.iter().skip(chars.len() - 2).collect();
    format!("{first}{}{last}", "*".repeat(chars.len() - 4))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_html() {
        assert_eq!(escape_html("a<&>b"), "a&lt;&amp;&gt;b");
        assert_eq!(escape_html("coba"), "coba");
    }

    #[test]
    fn formats_rupiah() {
        assert_eq!(format_rupiah(0), "Rp0");
        assert_eq!(format_rupiah(1_000), "Rp1.000");
        assert_eq!(format_rupiah(1_234_567), "Rp1.234.567");
        assert_eq!(format_rupiah(-5_000), "Rp-5.000");
    }

    #[test]
    fn channel_result_has_no_technical_details_or_markup() {
        let view = war_channel_result(
            "2026-12-19",
            "failed",
            "Kuota harian Xiaomi habis; coba lagi besok.",
            Some("widyanurbiantoro@gmail.com"),
        );
        assert!(view.markup.inline_keyboard.is_empty());
        assert!(view.text.contains("Kuota harian Xiaomi habis"));
        assert!(!view.text.contains("offset"));
        assert!(!view.text.contains("widyanurbiantoro"));
    }

    #[test]
    fn scheduled_channel_message_masks_identity() {
        let view = war_channel_scheduled("2026-12-21", "widyanurbiantoro@gmail.com");
        assert!(view.markup.inline_keyboard.is_empty());
        assert!(view.text.contains("2026-12-21"));
        assert!(view.text.contains("dijadwalkan"));
        assert!(!view.text.contains("widyanurbiantoro"));
    }

    #[test]
    fn masks_account_identity() {
        assert_eq!(
            mask_identity("widyanurbiantoro@gmail.com"),
            "wid*****@gmail.com"
        );
        assert_eq!(mask_identity("1234567890"), "12******90");
        assert_eq!(
            mask_identity("widyanurbiantoro@gmail.com/1234567890"),
            "wid*****@gmail.com/12******90"
        );
        assert_eq!(mask_identity("ab"), "**");
        assert_eq!(mask_identity(""), "");
    }

    #[test]
    fn main_menu_is_admin_only() {
        let view = main_menu();
        let data: Vec<&str> = view
            .markup
            .inline_keyboard
            .iter()
            .flatten()
            .filter_map(|button| match &button.kind {
                teloxide::types::InlineKeyboardButtonKind::CallbackData(data) => {
                    Some(data.as_str())
                }
                _ => None,
            })
            .collect();
        assert!(data.contains(&"admin:packages"));
        assert!(data.contains(&"menu:help"));
        assert!(!data.contains(&"menu:accounts"));
        assert!(!data.contains(&"menu:buy"));
        assert!(view.text.contains("Admin"));
    }
}
