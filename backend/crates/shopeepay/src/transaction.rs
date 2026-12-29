//! Client HTTP API ShopeePay Partner (envelope-based, token di body).

use serde_json::{Value, json};

use crate::error::{Error, Result};
use crate::types::{ShopeePayTransaction, parse_id_amount};

use std::time::Duration;

const PAY_BASE_URL: &str = "https://shopeepay.shopee.co.id";
const TRANSACTIONS_PATH: &str = "/merchant/v1/partner-web/get-transaction-list";
const INVALID_TOKEN_CODES: [&str; 2] = ["200020", "2010000"];
const PAGE_SIZE: u32 = 10;

/// Filter rentang waktu untuk polling transaksi.
#[derive(Debug, Clone)]
pub struct TransactionFilter {
    pub start_time: i64,
    pub end_time: i64,
}

/// Client read-only untuk feed transaksi ShopeePay Partner.
///
/// Token `B:...` disimpan di body (`data.metadata.token`), header `X-Token`
/// kosong — pola web client partner. Satu instance per merchant; jangan
/// dipakai bersama lintas thread (cookie jar tidak dipakai).
#[derive(Debug, Clone)]
pub struct ShopeePayClient {
    http: reqwest::Client,
    token: String,
    store_id: String,
    merchant_id: String,
}

impl ShopeePayClient {
    pub fn new(token: String) -> Self {
        let token = token.trim().to_string();
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            http,
            token,
            store_id: String::new(),
            merchant_id: String::new(),
        }
    }

    /// Batasi hasil ke satu store/merchant (kosong = tidak difilter).
    #[must_use]
    pub fn with_scope(
        mut self,
        store_id: impl Into<String>,
        merchant_id: impl Into<String>,
    ) -> Self {
        self.store_id = store_id.into().trim().to_string();
        self.merchant_id = merchant_id.into().trim().to_string();
        self
    }

    pub fn from_env() -> Self {
        let token = std::env::var("SHOPEEPAY_TOKEN").unwrap_or_default();
        let store_id = std::env::var("SHOPEEPAY_STORE_ID").unwrap_or_default();
        let merchant_id = std::env::var("SHOPEEPAY_MERCHANT_ID").unwrap_or_default();
        Self::new(token).with_scope(store_id, merchant_id)
    }

    #[must_use]
    pub fn is_configured(&self) -> bool {
        // Template lama selalu diawali `B:`, tapi sebagian token merchant
        // baru tidak. Server yang menentukan valid/tidaknya token, bukan
        // prefiksnya — cukup terima token apa pun yang terisi.
        !self.token.trim().is_empty()
    }

    /// Ambil daftar transaksi masuk (service `[1, 3]`) dalam rentang waktu.
    ///
    /// `max_pages` membatasi kursor `next_position`; bila terpotong,
    /// kursor terakhir dikembalikan agar pemanggil bisa melanjutkan.
    pub async fn transactions(
        &self,
        filter: &TransactionFilter,
        max_pages: u32,
    ) -> Result<(Vec<ShopeePayTransaction>, Option<String>)> {
        if !self.is_configured() {
            return Err(Error::SessionDead("SHOPEEPAY_TOKEN belum diisi".into()));
        }

        let mut out: Vec<ShopeePayTransaction> = Vec::new();
        let mut cursor: Option<String> = None;
        let pages = max_pages.max(1);

        for _ in 0..pages {
            let body = self
                .post_payment(
                    TRANSACTIONS_PATH,
                    json!({
                        "pageSize": PAGE_SIZE,
                        "filter": {
                            "startTime": filter.start_time,
                            "endTime": filter.end_time,
                            "serviceList": [1, 3],
                        },
                        "sorter": {"field": "createTime", "order": "descend"},
                        "next_position": cursor.clone().unwrap_or_default(),
                    }),
                )
                .await?;

            let data = body.get("data").cloned().unwrap_or(Value::Null);
            let list = data
                .get("list")
                .cloned()
                .unwrap_or(Value::Array(Vec::new()));
            if let Some(arr) = list.as_array() {
                for raw in arr {
                    if let Some(tx) = normalize(raw) {
                        if !self.store_id.is_empty() && tx.store_id != self.store_id {
                            continue;
                        }
                        if !self.merchant_id.is_empty() && tx.merchant_id != self.merchant_id {
                            continue;
                        }
                        out.push(tx);
                    }
                }
            }

            let next = data
                .get("next_position")
                .and_then(Value::as_str)
                .map(str::to_string);
            if next.is_some() {
                if next == cursor {
                    return Err(Error::CursorStuck);
                }
                cursor = next;
            } else {
                break;
            }
        }

        Ok((out, cursor))
    }

    async fn post_payment(&self, path: &str, payload: Value) -> Result<Value> {
        let body = json!({
            "data": {
                "metadata": {
                    "token": &self.token,
                    "language": "id",
                    "timezone": "Asia/Jakarta",
                },
            },
        });
        let payload_obj: serde_json::Map<String, Value> =
            payload.as_object().cloned().unwrap_or_default();
        let mut data_obj: serde_json::Map<String, Value> = body
            .get("data")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for (k, v) in payload_obj {
            data_obj.insert(k, v);
        }
        let mut merged = body.clone();
        merged["data"] = Value::Object(data_obj);

        let response = self
            .http
            .post(format!("{PAY_BASE_URL}{path}"))
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .header("X-Token", "")
            .header(
                "X-Timestamp-Ms",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis().to_string())
                    .unwrap_or_default(),
            )
            .json(&merged)
            .send()
            .await?;

        let status = response.status().as_u16();
        let text = response.text().await.map_err(|_| Error::InvalidJson)?;
        let parsed: Value = serde_json::from_str(&text).map_err(|_| Error::InvalidJson)?;

        let code = parsed
            .get("code")
            .cloned()
            .unwrap_or(Value::Null)
            .to_string();
        let reason = parsed
            .get("msg")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();

        if (200..300).contains(&status) && code == "0" {
            return Ok(parsed);
        }

        if status == 401 || INVALID_TOKEN_CODES.contains(&code.as_str()) {
            return Err(Error::SessionDead(code));
        }
        Err(Error::ApiError { code, reason })
    }
}

fn id_string(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}

fn normalize(raw: &Value) -> Option<ShopeePayTransaction> {
    let tx_id = id_string(raw.get("transactionId"));
    if tx_id.is_empty() {
        return None;
    }
    let amount = match raw.get("amount") {
        Some(Value::String(text)) => parse_id_amount(text)?,
        Some(Value::Number(number)) => number.as_i64()?,
        _ => return None,
    };
    let create_time = raw.get("createTime")?.as_i64()?;
    let status = raw.get("status").and_then(Value::as_i64).unwrap_or(-1);
    let store_id = id_string(raw.get("storeId"));
    let merchant_id = id_string(raw.get("merchantId"));
    let service = raw
        .get("service")
        .and_then(Value::as_i64)
        .or_else(|| raw.get("transactionType").and_then(Value::as_i64))
        .unwrap_or(0);

    Some(ShopeePayTransaction {
        transaction_id: tx_id,
        amount_idr: amount,
        create_time,
        status,
        completed: status == 3,
        store_id,
        merchant_id,
        payment_type: format!("shopee:{service}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw_transaction(id: &str, amount: &str, status: i64) -> Value {
        json!({
            "transactionId": id,
            "amount": amount,
            "createTime": 1797868800,
            "status": status,
            "service": 1,
            "storeId": "123",
            "merchantId": "456",
        })
    }

    #[test]
    fn normalize_extracts_fields() {
        let tx = normalize(&raw_transaction("tx-1", "409.662", 3)).unwrap();
        assert_eq!(tx.transaction_id, "tx-1");
        assert_eq!(tx.amount_idr, 409662);
        assert!(tx.completed);
        assert_eq!(tx.store_id, "123");
        assert_eq!(tx.payment_type, "shopee:1");
    }

    #[test]
    fn normalize_accepts_numeric_ids() {
        let tx = normalize(&json!({
            "transactionId": 264693445089687719_i64,
            "amount": "30.043",
            "createTime": 1797868800,
            "status": 3,
            "storeId": 24088792,
            "merchantId": 25072825,
        }))
        .unwrap();
        assert_eq!(tx.transaction_id, "264693445089687719");
        assert_eq!(tx.amount_idr, 30043);
        assert_eq!(tx.store_id, "24088792");
        assert_eq!(tx.merchant_id, "25072825");
    }

    #[test]
    fn normalize_skips_incomplete_rows() {
        assert!(normalize(&json!({"transactionId": "x"})).is_none());
        assert!(normalize(&json!({"transactionId": "x", "amount": "1.00"})).is_none());
    }
}
