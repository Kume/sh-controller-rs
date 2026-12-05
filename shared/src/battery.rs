//! バッテリー電圧の計算（ボード非依存の部分）。

/// 分圧回路の情報から、ADC 端子の電圧 [mV] をバッテリー電圧 [mV] に戻す。
///
/// `r_top`: バッテリー側の抵抗、`r_bottom`: GND 側の抵抗（単位は揃っていれば何でもよい）
pub const fn undo_divider(pin_mv: u32, r_top: u32, r_bottom: u32) -> u32 {
    pin_mv * (r_top + r_bottom) / r_bottom
}

/// 1 セル LiPo の電圧 [mV] → 残量 [%] の目安。
///
/// 放電カーブは電池と負荷で変わるので、あくまで目安の折れ線近似。
/// 実機で測ってこのテーブルを調整するのがおすすめ。
pub fn lipo_percent(mv: u32) -> u8 {
    // (電圧 mV, 残量 %) を電圧の高い順に
    const TABLE: [(u32, u32); 11] = [
        (4200, 100),
        (4100, 92),
        (4000, 83),
        (3900, 70),
        (3800, 55),
        (3750, 45),
        (3700, 33),
        (3650, 20),
        (3600, 10),
        (3500, 4),
        (3300, 0),
    ];
    if mv >= TABLE[0].0 {
        return 100;
    }
    for w in TABLE.windows(2) {
        let (hi_mv, hi_p) = w[0];
        let (lo_mv, lo_p) = w[1];
        if mv >= lo_mv {
            // 線形補間
            return (lo_p + (mv - lo_mv) * (hi_p - lo_p) / (hi_mv - lo_mv)) as u8;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xiao_divider() {
        // XIAO nRF52840: 1MΩ / 510kΩ。4.2V のとき端子は約 1.418V
        assert_eq!(undo_divider(1418, 1000, 510), 4198);
    }

    #[test]
    fn percent_edges() {
        assert_eq!(lipo_percent(4300), 100);
        assert_eq!(lipo_percent(4200), 100);
        assert_eq!(lipo_percent(3300), 0);
        assert_eq!(lipo_percent(3000), 0);
    }

    #[test]
    fn percent_interpolates_and_is_monotonic() {
        assert_eq!(lipo_percent(3850), 62);
        let mut prev = 0;
        for mv in (3000..=4300).step_by(10) {
            let p = lipo_percent(mv);
            assert!(p >= prev, "{mv} mV -> {p}% < {prev}%");
            prev = p;
        }
    }
}
