//! Estimasi latency satu arah dari RTT TCP ke endpoint Mi Community.

use std::time::{Duration, Instant};

use tokio::net::TcpStream;

pub const API_HOST: &str = "sgp-api.buy.mi.com";
pub const API_PORT: u16 = 443;

const SAMPLE_TIMEOUT: Duration = Duration::from_secs(3);

/// Setengah median RTT (ms). `None` bila semua sampel gagal.
pub async fn measure_one_way(samples: usize) -> Option<i64> {
    measure_one_way_via(samples, None).await
}

/// Seperti [`measure_one_way`] tetapi melewati client HTTP akun (termasuk
/// proxy dan TLS pool reqwest) sehingga mengukur jalur apply yang sebenarnya.
pub async fn measure_one_way_via(
    samples: usize,
    client: Option<&micommunity::MiCommunityClient>,
) -> Option<i64> {
    let mut rtts = Vec::with_capacity(samples);
    for _ in 0..samples.max(1) {
        let start = Instant::now();
        let ok = match client {
            Some(client) => {
                matches!(
                    tokio::time::timeout(SAMPLE_TIMEOUT, client.state()).await,
                    Ok(Ok(_))
                )
            }
            None => {
                let connected =
                    tokio::time::timeout(SAMPLE_TIMEOUT, TcpStream::connect((API_HOST, API_PORT)))
                        .await;
                if let Ok(Ok(stream)) = connected {
                    drop(stream);
                    true
                } else {
                    false
                }
            }
        };
        if ok {
            rtts.push(i64::try_from(start.elapsed().as_millis()).unwrap_or(i64::MAX));
        }
    }
    median(&mut rtts).map(|rtt| rtt / 2)
}

/// Median; untuk jumlah genap memakai nilai atas. Input diurutkan in-place.
#[must_use]
pub fn median(values: &mut [i64]) -> Option<i64> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable();
    Some(values[values.len() / 2])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn median_handles_odd_even_and_empty() {
        assert_eq!(median(&mut [30, 10, 20]), Some(20));
        assert_eq!(median(&mut [40, 10, 30, 20]), Some(30));
        assert_eq!(median(&mut []), None);
    }

    #[test]
    fn one_way_is_never_scheduled() {
        // Tidak memanggil jaringan di test; cukup memastikan helper median dipakai.
        assert_eq!(median(&mut [100, 200]).map(|rtt| rtt / 2), Some(100));
    }
}
