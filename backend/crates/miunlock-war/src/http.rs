//! Pembuatan client HTTP per akun, termasuk proxy egress opsional.

use std::time::Duration;

use reqwest::Proxy;

/// Bangun client dengan timeout tetap dan proxy per akun bila diisi.
///
/// Proxy harus stabil untuk satu akun; jangan merotasi IP.
pub fn build_client(proxy_url: Option<&str>) -> Result<reqwest::Client, reqwest::Error> {
    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .connect_timeout(Duration::from_secs(10));

    if let Some(url) = proxy_url.map(str::trim).filter(|url| !url.is_empty()) {
        builder = builder.proxy(Proxy::all(url)?);
    }

    builder.build()
}

/// Sembunyikan kredensial proxy sebelum ditampilkan di chat/log.
#[must_use]
pub fn mask_proxy(proxy_url: &str) -> String {
    // Password bisa mengandung `@`; host adalah bagian setelah `@` terakhir.
    if let Some((scheme, rest)) = proxy_url.split_once("://") {
        return match rest.rsplit_once('@') {
            Some((_, host)) => format!("{scheme}://***@{host}"),
            None => proxy_url.to_string(),
        };
    }
    // Tanpa skema (reqwest menerima `user:pass@host:port`): tetap mask.
    match proxy_url.rsplit_once('@') {
        Some((_, host)) => format!("***@{host}"),
        None => proxy_url.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_client_without_and_with_proxy() {
        assert!(build_client(None).is_ok());
        assert!(build_client(Some("")).is_ok());
        assert!(build_client(Some("http://user:pass@127.0.0.1:8080")).is_ok());
        assert!(build_client(Some("bukan url")).is_err());
    }

    #[test]
    fn masks_proxy_credentials() {
        assert_eq!(
            mask_proxy("http://user:secret@proxy.example:8000"),
            "http://***@proxy.example:8000"
        );
        assert_eq!(
            mask_proxy("http://proxy.example:8000"),
            "http://proxy.example:8000"
        );
        assert_eq!(mask_proxy("bukan url"), "bukan url");
    }
}
