//! Pemetaan respons JSON Mi Community menjadi hasil yang siap ditampilkan.
//!
//! Fungsi di sini murni (tanpa jaringan) dan mengikuti tabel kode di README.

use serde_json::Value;

/// Kode error generik saat API mengembalikan kode yang tidak dikenal.
pub const API_ERROR: i64 = -1;

/// Hasil terparse dengan kode dan pesan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedResult {
    pub code: i64,
    pub message: String,
}

impl ParsedResult {
    #[must_use]
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// Hasil endpoint info: data mentah saat sukses, error terparse saat gagal.
#[derive(Debug, Clone, PartialEq)]
pub enum InfoOutcome {
    Data(Value),
    Error(ParsedResult),
}

/// Kode hasil [`state`].
pub mod state_code {
    /// Sudah mendapat izin unlock.
    pub const GRANTED: i64 = 1;
    /// Boleh mengajukan.
    pub const CAN_APPLY: i64 = 2;
    /// Akun kena batas/error.
    pub const ACCOUNT_ERROR: i64 = 3;
    /// Akun belum berumur 30 hari.
    pub const REGISTERED_UNDER_30_DAYS: i64 = 4;
}

/// Kode hasil [`apply`].
pub mod apply_code {
    /// Pengajuan berhasil.
    pub const SUCCESS: i64 = 1;
    /// Akun kena batas/error.
    pub const ACCOUNT_ERROR: i64 = 2;
    /// Kuota harian habis.
    pub const QUOTA_REACHED: i64 = 3;
    /// Pengajuan gagal, coba lagi nanti.
    pub const FAILED: i64 = 4;
    /// Coba lagi dalam satu menit.
    pub const RETRY_IN_A_MINUTE: i64 = 5;
    /// Coba lagi nanti.
    pub const RETRY_LATER: i64 = 6;
}

/// Terjemahkan kode error API Xiaomi menjadi pesan yang dikenal.
#[must_use]
pub fn check_code_response(code: i64, default_msg: &str) -> String {
    let message = match code {
        100_001 => "参数错误",
        100_002 => "csrf token 验证失败",
        100_003 => "操作失败",
        100_004 => "登录",
        100_005 => "命中关键词（话题）",
        100_008 => "错误码 100008",
        100_009 => "You have been banned from posting contents",
        100_010 => "没有编辑权限",
        100_011 => "用户名已经被占用",
        100_012 => "用户已经修改过用户名",
        100_013 => "没有新增权限",
        700_001 => "delete account wait",
        700_002 => "delete data done",
        700_003 => "delete account done",
        1_010_020_006 => "私信用户被拉黑",
        _ => default_msg,
    };
    message.to_string()
}

fn code_of(value: &Value) -> i64 {
    // Kode hilang/bukan integer bukan sukses: kembalikan API_ERROR agar
    // pemanggil fail-closed, bukan jatuh ke cabang sukses.
    value
        .get("code")
        .and_then(Value::as_i64)
        .unwrap_or(API_ERROR)
}

fn data_of(value: &Value) -> Value {
    value.get("data").cloned().unwrap_or(Value::Null)
}

fn msg_of(value: &Value) -> &str {
    value.get("msg").and_then(Value::as_str).unwrap_or("")
}

/// Parse respons endpoint info.
#[must_use]
pub fn info(value: &Value) -> InfoOutcome {
    let code = code_of(value);
    if code != 0 {
        return InfoOutcome::Error(ParsedResult::new(
            API_ERROR,
            check_code_response(code, msg_of(value)),
        ));
    }
    InfoOutcome::Data(data_of(value))
}

/// Parse respons endpoint state.
#[must_use]
pub fn state(value: &Value) -> ParsedResult {
    let code = code_of(value);
    if code != 0 {
        return ParsedResult::new(API_ERROR, check_code_response(code, msg_of(value)));
    }

    let data = data_of(value);
    let is_pass = data.get("is_pass").and_then(Value::as_i64).unwrap_or(0);
    let button_state = data
        .get("button_state")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let deadline = data
        .get("deadline_format")
        .and_then(Value::as_str)
        .unwrap_or("");

    if is_pass == 1 {
        return ParsedResult::new(
            state_code::GRANTED,
            format!(
                "You have been granted access to unlock until Beijing time {deadline} (mm/dd/yyyy)"
            ),
        );
    }

    match button_state {
        1 => ParsedResult::new(state_code::CAN_APPLY, "Apply for unlocking"),
        2 => ParsedResult::new(
            state_code::ACCOUNT_ERROR,
            format!("Account Error Please try again after {deadline} (mm/dd)"),
        ),
        _ => ParsedResult::new(
            state_code::REGISTERED_UNDER_30_DAYS,
            "Account must be registered over 30 days",
        ),
    }
}

/// Parse respons endpoint apply.
#[must_use]
pub fn apply(value: &Value) -> ParsedResult {
    let code = code_of(value);
    if code != 0 {
        return ParsedResult::new(API_ERROR, check_code_response(code, msg_of(value)));
    }

    let data = data_of(value);
    let apply_result = data.get("apply_result").and_then(Value::as_i64);
    let deadline = data
        .get("deadline_format")
        .and_then(Value::as_str)
        .unwrap_or("");

    match apply_result {
        Some(1) => ParsedResult::new(apply_code::SUCCESS, "Application Successful"),
        Some(2) | Some(4) => ParsedResult::new(
            apply_code::ACCOUNT_ERROR,
            format!("Account Error Please try again after {deadline} (mm/dd)"),
        ),
        Some(3) => {
            let (date, time) = deadline.split_once(' ').unwrap_or((deadline, "00:00"));
            ParsedResult::new(
                apply_code::QUOTA_REACHED,
                format!(
                    "Application quota limit reached,please try again after {date} (mm/dd) {time} (GMT+8)"
                ),
            )
        }
        Some(5) => ParsedResult::new(
            apply_code::FAILED,
            "Sorry, application failed Please try again later",
        ),
        Some(6) => ParsedResult::new(
            apply_code::RETRY_IN_A_MINUTE,
            "Please try again in a minute",
        ),
        Some(7) => ParsedResult::new(apply_code::RETRY_LATER, "Please try again later"),
        other => ParsedResult::new(API_ERROR, format!("Unknown apply_result: {other:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn state_granted() {
        let value = json!({
            "code": 0,
            "data": {"is_pass": 1, "button_state": 0, "deadline_format": "12/31/2026"}
        });
        let result = state(&value);
        assert_eq!(result.code, state_code::GRANTED);
        assert!(result.message.contains("12/31/2026"));
    }

    #[test]
    fn state_can_apply() {
        let value = json!({"code": 0, "data": {"is_pass": 0, "button_state": 1}});
        assert_eq!(state(&value), ParsedResult::new(2, "Apply for unlocking"));
    }

    #[test]
    fn state_account_error() {
        let value = json!({
            "code": 0,
            "data": {"is_pass": 0, "button_state": 2, "deadline_format": "12/17"}
        });
        let result = state(&value);
        assert_eq!(result.code, state_code::ACCOUNT_ERROR);
        assert!(result.message.contains("12/17"));
    }

    #[test]
    fn state_registered_under_30_days() {
        let value = json!({"code": 0, "data": {"is_pass": 0, "button_state": 0}});
        assert_eq!(state(&value).code, state_code::REGISTERED_UNDER_30_DAYS);
    }

    #[test]
    fn state_api_error_uses_known_message() {
        let value = json!({"code": 100004, "msg": "ignored"});
        assert_eq!(state(&value), ParsedResult::new(API_ERROR, "登录"));
    }

    #[test]
    fn state_api_error_falls_back_to_msg() {
        let value = json!({"code": 123456, "msg": "unknown"});
        assert_eq!(state(&value), ParsedResult::new(API_ERROR, "unknown"));
    }

    #[test]
    fn apply_success() {
        let value = json!({"code": 0, "data": {"apply_result": 1}});
        assert_eq!(apply(&value).code, apply_code::SUCCESS);
    }

    #[test]
    fn apply_account_error_for_2_and_4() {
        for apply_result in [2, 4] {
            let value = json!({"code": 0, "data": {"apply_result": apply_result, "deadline_format": "12/17"}});
            let result = apply(&value);
            assert_eq!(result.code, apply_code::ACCOUNT_ERROR);
            assert!(result.message.contains("12/17"));
        }
    }

    #[test]
    fn apply_quota_reached_splits_deadline() {
        let value = json!({
            "code": 0,
            "data": {"apply_result": 3, "deadline_format": "12/17 00:00"}
        });
        let result = apply(&value);
        assert_eq!(result.code, apply_code::QUOTA_REACHED);
        assert!(result.message.contains("12/17 (mm/dd) 00:00 (GMT+8)"));
    }

    #[test]
    fn apply_quota_reached_without_time() {
        let value = json!({"code": 0, "data": {"apply_result": 3, "deadline_format": "12/17"}});
        let result = apply(&value);
        assert!(result.message.contains("12/17 (mm/dd) 00:00 (GMT+8)"));
    }

    #[test]
    fn apply_transient_codes() {
        for (apply_result, code) in [(5, 4), (6, 5), (7, 6)] {
            let value = json!({"code": 0, "data": {"apply_result": apply_result}});
            assert_eq!(apply(&value).code, code);
        }
    }

    #[test]
    fn apply_unknown_result_is_api_error() {
        let value = json!({"code": 0, "data": {"apply_result": 99}});
        let result = apply(&value);
        assert_eq!(result.code, API_ERROR);
        assert!(result.message.contains("99"));
    }

    #[test]
    fn info_success_returns_data() {
        let value = json!({"code": 0, "data": {"userId": 7}});
        assert_eq!(info(&value), InfoOutcome::Data(json!({"userId": 7})));
    }

    #[test]
    fn info_error_returns_parsed_error() {
        let value = json!({"code": 100004, "msg": "expired"});
        assert_eq!(
            info(&value),
            InfoOutcome::Error(ParsedResult::new(API_ERROR, "登录"))
        );
    }
}
