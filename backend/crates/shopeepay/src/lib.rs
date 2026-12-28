//! Client + parser API transaksi ShopeePay Partner (QRIS statis, polling).
//!
//! Semua endpoint memakai envelope `{code, msg, data}`; token `B:...`
//! dikirim lewat `data.metadata.token` (bukan cookie jar), header `X-Token`
//! sengaja kosong — persis pola web client ShopeePay Partner.

mod error;
mod transaction;
mod types;

pub use error::{Error, Result};
pub use transaction::{ShopeePayClient, TransactionFilter};
pub use types::ShopeePayTransaction;
