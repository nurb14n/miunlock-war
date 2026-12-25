//! Perhitungan waktu kirim dan aturan offset adaptif.
//!
//! `offset_ms` bersifat relatif terhadap 00:00 GMT+8: negatif berarti kirim
//! lebih awal dari perkiraan tiba tepat waktu, positif berarti lebih telat.

use crate::time;

/// Batas dan langkah penyesuaian offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OffsetPolicy {
    pub min_ms: i64,
    pub max_ms: i64,
    pub step_ms: i64,
}

impl Default for OffsetPolicy {
    fn default() -> Self {
        Self {
            min_ms: -5_000,
            max_ms: 100,
            step_ms: 50,
        }
    }
}

impl OffsetPolicy {
    #[must_use]
    pub fn clamp(&self, value: i64) -> i64 {
        value.clamp(self.min_ms, self.max_ms)
    }
}

/// Hasil satu percobaan war yang relevan untuk penyesuaian offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OffsetOutcome {
    /// Pengajuan berhasil; offset dipertahankan.
    Success,
    /// Kuota habis. `response_after_midnight` menandakan respons Xiaomi datang
    /// setelah 00:00 GMT+8, dan `response_delay_ms` adalah jeda kirim ke respons.
    QuotaReached {
        response_after_midnight: bool,
        response_delay_ms: i64,
    },
    /// Kegagalan sementara (kode 4-6); offset tidak diubah.
    Transient,
    /// Akun kena batas; offset tidak diubah.
    AccountError,
    /// Hasil tidak diketahui; offset tidak diubah sampai rekonsiliasi.
    Unknown,
}

/// Hari kuota yang dikenai oleh penolakan apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuotaDay {
    /// Kuota hari sebelum war: request diproses sebelum tengah malam.
    Previous,
    /// Kuota hari target: request diproses setelah tengah malam.
    Target,
    /// Tidak bisa ditentukan dari pesan.
    Unknown,
}

/// Tentukan hari kuota dari pesan `try again after MM/DD ...`.
///
/// `midnight_ms` adalah 00:00 GMT+8 dari tanggal war. Pesan yang menyebut
/// tanggal war berarti request masuk kuota hari lama; tanggal berikutnya
/// berarti request sudah masuk hari target.
#[must_use]
pub fn quota_day(message: &str, midnight_ms: i64) -> QuotaDay {
    let Some((month, day)) = retry_mmdd(message) else {
        return QuotaDay::Unknown;
    };
    let (_, war_month, war_day) = time::date_gmt8(midnight_ms);
    let (_, next_month, next_day) = time::date_gmt8(midnight_ms.saturating_add(time::DAY_MS));
    if (month, day) == (war_month, war_day) {
        QuotaDay::Previous
    } else if (month, day) == (next_month, next_day) {
        QuotaDay::Target
    } else {
        QuotaDay::Unknown
    }
}

/// Ambil `MM/DD` setelah kata `after` pada pesan.
fn retry_mmdd(message: &str) -> Option<(u32, u32)> {
    let rest = message.split("after ").nth(1)?;
    let token = rest.split([' ', '(', ',']).next()?;
    let (month, day) = token.split_once('/')?;
    Some((month.trim().parse().ok()?, day.trim().parse().ok()?))
}

/// Hitung offset berikutnya dari hasil percobaan terakhir.
///
/// Jika respons datang setelah tengah malam, pengiriman digeser lebih awal
/// satu langkah ([`OffsetPolicy::step_ms`]) saja. Jeda respons (`queue_ms`
/// Xiaomi bisa beberapa detik) tidak dipakai sebagai besar geseran karena
/// akan menggeser jauh ke kuota hari lama. Jika respons datang sebelum
/// tengah malam, pengajuan dianggap masuk kuota hari lama sehingga
/// pengiriman digeser lebih telat satu langkah ke arah 0. Batas awal dan
/// akhir mengikuti [`OffsetPolicy`]. Hasil lain tidak mengubah offset.
#[must_use]
pub fn next_offset(current_ms: i64, outcome: OffsetOutcome, policy: OffsetPolicy) -> i64 {
    match outcome {
        OffsetOutcome::QuotaReached {
            response_after_midnight: true,
            ..
        } => policy.clamp(current_ms.saturating_sub(policy.step_ms)),
        OffsetOutcome::QuotaReached {
            response_after_midnight: false,
            ..
        } => policy.clamp(current_ms.saturating_add(policy.step_ms)),
        OffsetOutcome::Success
        | OffsetOutcome::Transient
        | OffsetOutcome::AccountError
        | OffsetOutcome::Unknown => policy.clamp(current_ms),
    }
}

/// Waktu kirim yang diinginkan dalam epoch milidetik.
#[must_use]
pub fn target_send_ms(midnight_ms: i64, one_way_ms: i64, offset_ms: i64) -> i64 {
    midnight_ms - one_way_ms + offset_ms
}

/// Perkiraan waktu request tiba di server.
#[must_use]
pub fn estimated_arrival_ms(send_ms: i64, one_way_ms: i64) -> i64 {
    send_ms + one_way_ms
}

/// Apakah request diperkirakan tiba sebelum tengah malam GMT+8.
#[must_use]
pub fn arrived_before_midnight(send_ms: i64, one_way_ms: i64, midnight_ms: i64) -> bool {
    estimated_arrival_ms(send_ms, one_way_ms) < midnight_ms
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIDNIGHT: i64 = 1_000_000;

    #[test]
    fn default_policy_matches_agreed_values() {
        let policy = OffsetPolicy::default();
        assert_eq!(
            (policy.min_ms, policy.max_ms, policy.step_ms),
            (-5_000, 100, 50)
        );
    }

    #[test]
    fn target_accounts_for_one_way_and_offset() {
        assert_eq!(target_send_ms(MIDNIGHT, 80, -50), MIDNIGHT - 130);
        assert_eq!(target_send_ms(MIDNIGHT, 80, 0), MIDNIGHT - 80);
    }

    #[test]
    fn arrival_estimation() {
        assert_eq!(estimated_arrival_ms(MIDNIGHT - 80, 80), MIDNIGHT);
        assert!(arrived_before_midnight(MIDNIGHT - 100, 80, MIDNIGHT));
        assert!(!arrived_before_midnight(MIDNIGHT - 50, 80, MIDNIGHT));
    }

    #[test]
    fn quota_response_before_midnight_sends_later_gradually() {
        let policy = OffsetPolicy::default();
        let mut offset = -500;
        for expected in [-450, -400, -350] {
            offset = next_offset(
                offset,
                OffsetOutcome::QuotaReached {
                    response_after_midnight: false,
                    response_delay_ms: 3_000,
                },
                policy,
            );
            assert_eq!(offset, expected);
        }
    }

    #[test]
    fn quota_response_after_midnight_shifts_by_one_step_only() {
        let policy = OffsetPolicy::default();
        for delay in [0, 100, 4_109] {
            let next = next_offset(
                -100,
                OffsetOutcome::QuotaReached {
                    response_after_midnight: true,
                    response_delay_ms: delay,
                },
                policy,
            );
            assert_eq!(next, -150, "delay {delay} ms tidak boleh overshoot");
        }
    }

    #[test]
    fn quota_response_after_midnight_respects_policy_min() {
        let policy = OffsetPolicy {
            min_ms: -500,
            ..OffsetPolicy::default()
        };
        let next = next_offset(
            -480,
            OffsetOutcome::QuotaReached {
                response_after_midnight: true,
                response_delay_ms: 3_035,
            },
            policy,
        );
        assert_eq!(next, -500);
    }

    #[test]
    fn quota_after_midnight_never_passes_policy_min() {
        let policy = OffsetPolicy {
            min_ms: -500,
            ..OffsetPolicy::default()
        };
        for current in [-480, -500, -1_000] {
            let next = next_offset(
                current,
                OffsetOutcome::QuotaReached {
                    response_after_midnight: true,
                    response_delay_ms: 5_000,
                },
                policy,
            );
            assert_eq!(next, -500);
        }
    }

    #[test]
    fn quota_day_reads_retry_date() {
        const DEC17: i64 = 1_797_436_800_000;
        assert_eq!(
            quota_day(
                "Application quota limit reached,please try again after 12/17 (mm/dd) 00:00 (GMT+8)",
                DEC17
            ),
            QuotaDay::Previous
        );
        assert_eq!(
            quota_day(
                "Application quota limit reached,please try again after 12/18 (mm/dd) 00:00 (GMT+8)",
                DEC17
            ),
            QuotaDay::Target
        );
        assert_eq!(quota_day("tanpa tanggal", DEC17), QuotaDay::Unknown);
        assert_eq!(quota_day("try again after 11/30", DEC17), QuotaDay::Unknown);
    }

    #[test]
    fn quota_day_handles_year_rollover_and_single_digits() {
        const DEC17: i64 = 1_797_436_800_000;
        let dec31 = DEC17 + 14 * time::DAY_MS;
        assert_eq!(quota_day("after 12/31", dec31), QuotaDay::Previous);
        assert_eq!(quota_day("after 01/01", dec31), QuotaDay::Target);

        let jan5 = DEC17 + 19 * time::DAY_MS;
        assert_eq!(quota_day("after 1/5", jan5), QuotaDay::Previous);
        assert_eq!(quota_day("after 1/6", jan5), QuotaDay::Target);
    }

    #[test]
    fn tiny_response_delay_still_uses_one_step() {
        let policy = OffsetPolicy::default();
        let next = next_offset(
            -100,
            OffsetOutcome::QuotaReached {
                response_after_midnight: true,
                response_delay_ms: 0,
            },
            policy,
        );
        assert_eq!(next, -150);
    }

    #[test]
    fn offsets_are_clamped() {
        let policy = OffsetPolicy::default();
        assert_eq!(next_offset(500, OffsetOutcome::Success, policy), 100);
        assert_eq!(next_offset(-9_000, OffsetOutcome::Success, policy), -5_000);
        assert_eq!(
            next_offset(
                100,
                OffsetOutcome::QuotaReached {
                    response_after_midnight: false,
                    response_delay_ms: 3_000
                },
                policy
            ),
            100
        );
        assert_eq!(
            next_offset(
                -4_960,
                OffsetOutcome::QuotaReached {
                    response_after_midnight: true,
                    response_delay_ms: 3_000
                },
                policy
            ),
            -5_000
        );
    }

    #[test]
    fn non_quota_outcomes_keep_offset() {
        let policy = OffsetPolicy::default();
        for outcome in [
            OffsetOutcome::Success,
            OffsetOutcome::Transient,
            OffsetOutcome::AccountError,
            OffsetOutcome::Unknown,
        ] {
            assert_eq!(next_offset(-50, outcome, policy), -50);
        }
    }
}
