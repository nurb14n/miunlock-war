//! Client HTTP API Mockara Gateway.

use std::time::Duration;

use serde_json::{Value, json};

use crate::error::{Error, Result};
use crate::types::{CreateChargeRequest, Transaction};

const DEFAULT_BASE_URL: &str = "https://api-gateway.mockara.my.id";

/// Client untuk API Mockara Gateway.
///
/// Auth memakai header `X-API-Key` (kunci project). Satu instance per
/// backend service; jangan dipakai bersama lintas thread.
#[derive(Clone)]
pub struct MockaraClient {
    http: reqwest::Client,
    base_url: String,
    api_key: String,
}

impl MockaraClient {
    /// Buat client dengan base URL dan API key eksplisit.
    #[must_use]
    pub fn new(base_url: impl Into<String>, api_key: impl Into<String>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            http,
            base_url: base_url.into().trim_end_matches('/').to_string(),
            api_key: api_key.into().trim().to_string(),
        }
    }

    /// Buat client dari env (`MOCKARA_API_KEY`, `MOCKARA_BASE_URL`).
    pub fn from_env() -> Self {
        let base_url =
            std::env::var("MOCKARA_BASE_URL").unwrap_or_else(|_| DEFAULT_BASE_URL.to_string());
        let api_key = std::env::var("MOCKARA_API_KEY").unwrap_or_default();
        Self::new(base_url, api_key)
    }

    /// API key belum diisi.
    #[must_use]
    pub fn is_configured(&self) -> bool {
        !self.api_key.trim().is_empty()
    }

    /// Buat charge QRIS. `expiry_seconds` adalah masa berlaku (detik).
    pub async fn create_charge(
        &self,
        order_id: &str,
        amount: i64,
        expiry_seconds: i64,
    ) -> Result<Transaction> {
        if !self.is_configured() {
            return Err(Error::Unconfigured);
        }
        let request = CreateChargeRequest {
            order_id: order_id.to_string(),
            amount,
            expiry_seconds,
        };
        let response = self
            .send(
                "POST",
                &format!("{}/v1/qris/charges", self.base_url),
                json!(request),
            )
            .await?;
        Self::parse_transaction(response)
    }

    /// Ambil status transaksi (opsional `sync=true` untuk sinkron ke
    /// provider). `sync=false` mengembalikan cache gateway.
    pub async fn get_transaction(&self, order_id: &str, sync: bool) -> Result<Transaction> {
        if !self.is_configured() {
            return Err(Error::Unconfigured);
        }
        let mut url = format!("{}/v1/transactions/{}", self.base_url, order_id);
        if sync {
            url.push_str("?sync=true");
        }
        let response = self.send("GET", &url, Value::Null).await?;
        Self::parse_transaction(response)
    }

    /// Batalkan transaksi (best-effort; hasil tergantung status di provider).
    pub async fn cancel_transaction(&self, order_id: &str) -> Result<Transaction> {
        if !self.is_configured() {
            return Err(Error::Unconfigured);
        }
        let url = format!("{}/v1/transactions/{}/cancel", self.base_url, order_id);
        let response = self.send("POST", &url, Value::Null).await?;
        Self::parse_transaction(response)
    }

    async fn send(&self, method: &str, url: &str, body: Value) -> Result<Value> {
        let response = if method == "POST" {
            self.http
                .post(url)
                .header("X-API-Key", &self.api_key)
                .header("Content-Type", "application/json")
                .json(&body)
                .send()
                .await
        } else {
            self.http
                .get(url)
                .header("X-API-Key", &self.api_key)
                .send()
                .await
        }
        .map_err(Error::Request)?;
        Self::finalize(response).await
    }

    async fn finalize(response: reqwest::Response) -> Result<Value> {
        let status = response.status();
        if !status.is_success() {
            let text = response.text().await.unwrap_or_default();
            let message =
                extract_error_message(&text).unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
            return Err(Error::Http {
                status: status.as_u16(),
                message,
            });
        }
        let text = response.text().await.map_err(Error::Request)?;
        Ok(serde_json::from_str(&text)?)
    }

    fn parse_transaction(response: Value) -> Result<Transaction> {
        serde_json::from_value(response).map_err(Error::InvalidJson)
    }
}

fn extract_error_message(text: &str) -> Option<String> {
    let value: Value = serde_json::from_str(text).ok()?;
    value
        .get("error")
        .and_then(Value::as_str)
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Transaction;
    use serde_json::json;

    #[test]
    fn parse_transaction_from_gateway_payload() {
        let raw = json!({
            "transaction_id": "c59cfd5e-e99b-407f-b9b-9cc229987e384",
            "order_id": "test-mw-1",
            "gateway_order_id": "MIUNLOCK-01MB2XY87DGME0PM30EH7H9VPK",
            "environment": "sandbox",
            "status": "pending",
            "payment_type": "qris",
            "amount": 15000,
            "currency": "IDR",
            "qris": {
                "qr_string": "000201...",
                "qr_url": "https://api.sandbox.midtrans.com/v2/qris/abc/qr-code"
            },
            "expires_at": "2026-12-30T07:49:24Z",
            "created_at": "2026-12-30T07:34:24.518701Z",
            "updated_at": "2026-12-30T07:34:24.518701Z"
        });
        let tx: Transaction = serde_json::from_value(raw).expect("parse harus berhasil");
        assert_eq!(tx.order_id, "test-mw-1");
        assert_eq!(tx.status, "pending");
        assert_eq!(tx.amount, 15000);
        assert_eq!(tx.currency, "IDR");
        assert!(tx.qr_string().is_some());
    }

    #[test]
    fn extract_error_message_reads_gateway_error() {
        let text = r#"{"error":"order_id already exists with different amount"}"#;
        assert_eq!(
            extract_error_message(text).as_deref(),
            Some("order_id already exists with different amount")
        );
    }

    #[test]
    fn create_charge_request_serializes_expected_fields() {
        let request = CreateChargeRequest {
            order_id: "mw-1".to_string(),
            amount: 15000,
            expiry_seconds: 1800,
        };
        let value = serde_json::to_value(&request).expect("serialize");
        assert_eq!(value["order_id"], "mw-1");
        assert_eq!(value["amount"], 15000);
        assert_eq!(value["expiry_seconds"], 1800);
    }
}
