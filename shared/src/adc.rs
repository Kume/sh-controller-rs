//! ADC の値の変換（ボード非依存の部分）。
//!
//! 電池の種類ごとの換算（残量 % など）は、電源構成が決まってからここに足す。

/// ADC の生の値を端子電圧 [mV] に変換する。
///
/// - `full_scale_mv`: ADC のフルスケール電圧（基準電圧 ÷ ゲイン）
/// - `resolution_bits`: 分解能（12bit なら 12）
///
/// 負の値（ノイズで 0 付近が少しマイナスになることがある）は 0 として扱う。
pub const fn raw_to_millivolts(raw: i16, full_scale_mv: u32, resolution_bits: u32) -> u16 {
    if raw <= 0 {
        return 0;
    }
    let mv = raw as u32 * full_scale_mv / (1 << resolution_bits);
    if mv > u16::MAX as u32 { u16::MAX } else { mv as u16 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_with_nrf_internal_reference() {
        // nRF52840: 内部基準 0.6V / ゲイン 1/6 → フルスケール 3.6V、12bit
        assert_eq!(raw_to_millivolts(0, 3600, 12), 0);
        assert_eq!(raw_to_millivolts(2048, 3600, 12), 1800);
        assert_eq!(raw_to_millivolts(4095, 3600, 12), 3599);
    }

    #[test]
    fn negative_is_zero() {
        assert_eq!(raw_to_millivolts(-3, 3600, 12), 0);
    }
}
