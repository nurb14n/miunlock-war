//! Client API Mockara Gateway.
//!
//! Gateway adalah proxy multi-project di depan 1 akun Midtrans
//! (Core API QRIS). Project memakai `X-API-Key`; endpoint-nya
//! sudah terdokumentasi di `docs/AI_AGENT.md` mockara-gateway.

pub mod client;
pub mod error;
pub mod types;

pub use client::MockaraClient;
pub use error::{Error, Result};
pub use types::{CreateChargeRequest, QrisInfo, Transaction};
