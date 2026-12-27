//! Sumber waktu: koreksi NTP opsional dan tidur presisi.

use std::time::{Duration, Instant};

use tokio::net::UdpSocket;

use crate::store::now_ms;

const NTP_UNIX_OFFSET_SECS: i64 = 2_208_988_800;
const NTP_PACKET_LEN: usize = 48;
const NTP_PORT: u16 = 123;
const NTP_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NtpSample {
    pub offset_ms: i64,
    pub round_trip_ms: i64,
}

/// Jam dinding dengan koreksi offset NTP.
#[derive(Debug, Clone, Copy, Default)]
pub struct Clock {
    offset_ms: i64,
}

impl Clock {
    #[must_use]
    pub fn new(offset_ms: i64) -> Self {
        Self { offset_ms }
    }

    #[must_use]
    pub fn now_ms(&self) -> i64 {
        now_ms().saturating_add(self.offset_ms)
    }
}

/// Query NTP sekali. `None` bila server tidak merespons atau paket tidak valid.
pub async fn measure_ntp(server: &str) -> Option<NtpSample> {
    let socket = UdpSocket::bind("0.0.0.0:0").await.ok()?;
    socket.connect((server, NTP_PORT)).await.ok()?;

    let mut packet = [0u8; NTP_PACKET_LEN];
    packet[0] = 0b00_100_011; // LI 0, versi 4, mode client
    let t1_ms = now_ms();
    let (secs, frac) = ntp_timestamp(t1_ms);
    packet[40..44].copy_from_slice(&secs.to_be_bytes());
    packet[44..48].copy_from_slice(&frac.to_be_bytes());

    socket.send(&packet).await.ok()?;
    let mut buffer = [0u8; NTP_PACKET_LEN];
    let len = tokio::time::timeout(NTP_TIMEOUT, socket.recv(&mut buffer))
        .await
        .ok()?
        .ok()?;
    let t4_ms = now_ms();
    parse_ntp_response(&buffer[..len], t1_ms, t4_ms)
}

/// Hitung offset jam dari paket NTP server.
///
/// `t1` = waktu kirim lokal, `t4` = waktu terima lokal; `t2`/`t3` diambil dari
/// paket (waktu terima/kirim di server).
#[must_use]
pub fn parse_ntp_response(packet: &[u8], t1_ms: i64, t4_ms: i64) -> Option<NtpSample> {
    if packet.len() < NTP_PACKET_LEN || packet[0] & 0x7 != 4 {
        return None;
    }
    let stratum = packet[1];
    if stratum == 0 || stratum > 15 {
        return None;
    }

    let t2_ms = ntp_to_unix_ms(read_u32(packet, 32)?, read_u32(packet, 36)?);
    let t3_ms = ntp_to_unix_ms(read_u32(packet, 40)?, read_u32(packet, 44)?);

    let offset_ms = ((t2_ms - t1_ms) + (t3_ms - t4_ms)) / 2;
    let round_trip_ms = (t4_ms - t1_ms) - (t3_ms - t2_ms);
    if round_trip_ms < 0 {
        return None;
    }
    Some(NtpSample {
        offset_ms,
        round_trip_ms,
    })
}

fn read_u32(packet: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(packet.get(at..at + 4)?.try_into().ok()?))
}

fn ntp_to_unix_ms(secs: u32, frac: u32) -> i64 {
    // Bulatkan pecahan ke milidetik terdekat.
    let frac_ms = (i64::from(frac) * 1000 + (1 << 31)) >> 32;
    (i64::from(secs) - NTP_UNIX_OFFSET_SECS) * 1000 + frac_ms
}

fn ntp_timestamp(ms: i64) -> (u32, u32) {
    let secs = ms.div_euclid(1000) + NTP_UNIX_OFFSET_SECS;
    let frac = (ms.rem_euclid(1000) as u64 * (1u64 << 32) / 1000) as u32;
    (u32::try_from(secs).unwrap_or(0), frac)
}

/// Tidur sampai `target`; 2 ms terakhir di-spin singkat, sisanya yield ke
/// runtime agar tidak memblokir thread Tokio pada container 1-core.
pub async fn sleep_until(target: Instant) {
    const SPIN_WINDOW: Duration = Duration::from_millis(2);
    loop {
        let now = Instant::now();
        if now >= target {
            return;
        }
        let remaining = target - now;
        if remaining > SPIN_WINDOW {
            tokio::time::sleep(remaining - SPIN_WINDOW).await;
        } else {
            tokio::task::yield_now().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet_with(t2_ms: i64, t3_ms: i64) -> [u8; NTP_PACKET_LEN] {
        let mut packet = [0u8; NTP_PACKET_LEN];
        packet[0] = 0b00_100_100; // versi 4, mode server
        packet[1] = 1;
        let (s2, f2) = ntp_timestamp(t2_ms);
        let (s3, f3) = ntp_timestamp(t3_ms);
        packet[32..36].copy_from_slice(&s2.to_be_bytes());
        packet[36..40].copy_from_slice(&f2.to_be_bytes());
        packet[40..44].copy_from_slice(&s3.to_be_bytes());
        packet[44..48].copy_from_slice(&f3.to_be_bytes());
        packet
    }

    #[test]
    fn computes_offset_and_round_trip() {
        let packet = packet_with(1100, 1150);
        let sample = parse_ntp_response(&packet, 1000, 1200).unwrap();
        assert_eq!(sample.offset_ms, 25);
        assert_eq!(sample.round_trip_ms, 150);
    }

    #[test]
    fn timestamp_conversion_roundtrips() {
        for base in [0, 1_797_436_800_000] {
            for ms in 0..1000 {
                let value = base + ms;
                let (secs, frac) = ntp_timestamp(value);
                assert!((ntp_to_unix_ms(secs, frac) - value).abs() <= 1);
            }
        }
    }

    #[test]
    fn rejects_invalid_packets() {
        assert_eq!(parse_ntp_response(&[0u8; 10], 0, 1), None);

        let mut wrong_mode = packet_with(1100, 1150);
        wrong_mode[0] = 0b00_100_011;
        assert_eq!(parse_ntp_response(&wrong_mode, 1000, 1200), None);

        let mut kiss_of_death = packet_with(1100, 1150);
        kiss_of_death[1] = 0;
        assert_eq!(parse_ntp_response(&kiss_of_death, 1000, 1200), None);
    }

    #[test]
    fn clock_applies_offset() {
        let before = now_ms();
        let now = Clock::new(5_000).now_ms();
        assert!(now >= before + 5_000);
    }
}
