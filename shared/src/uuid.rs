//! 独自 GATT サービスの UUID。
//!
//! Web アプリ側（Web Bluetooth）でも同じ値を使うので、ここを唯一の定義元にする。
//! 形式: `bf1dXXXX-2636-4e4e-a2e0-59738c3c70f4` の XXXX 部分だけを変えて採番する。
//!
//! | XXXX   | 用途                         |
//! |--------|------------------------------|
//! | 0x0100 | Device Status サービス              |
//! | 0x0101 | ├ 電池測定端子の電圧 [mV] (u16 LE)   |
//! | 0x0102 | └ 電池測定端子の ADC 生値 (i16 LE)   |
//!
//! キー設定の書き込みサービスだけは、既存の sh-config（Web Bluetooth）と互換にするため、
//! C++ 版（sh-controller-xiao）と同じ UUID を使う（`KEY_CONFIG_*`）。

/// 128bit UUID を Bluetooth の表記順（ビッグエンディアン）で作る。
const fn make(short: u16) -> [u8; 16] {
    let s = short.to_be_bytes();
    [
        0xbf, 0x1d, s[0], s[1], 0x26, 0x36, 0x4e, 0x4e, 0xa2, 0xe0, 0x59, 0x73, 0x8c, 0x3c, 0x70, 0xf4,
    ]
}

pub const DEVICE_STATUS_SERVICE: [u8; 16] = make(0x0100);
pub const ADC_MILLIVOLTS_CHAR: [u8; 16] = make(0x0101);
pub const ADC_RAW_CHAR: [u8; 16] = make(0x0102);

// 文字列表記。マクロに文字列リテラルしか書けない BLE スタック（nrf-softdevice）や
// Web アプリとの照合用。上のバイト列と一致することはテストで確認している。
pub const DEVICE_STATUS_SERVICE_STR: &str = "bf1d0100-2636-4e4e-a2e0-59738c3c70f4";
pub const ADC_MILLIVOLTS_CHAR_STR: &str = "bf1d0101-2636-4e4e-a2e0-59738c3c70f4";
pub const ADC_RAW_CHAR_STR: &str = "bf1d0102-2636-4e4e-a2e0-59738c3c70f4";

/// キー設定サービス（sh-config の KeyConfigService.ts の serviceUuid）
pub const KEY_CONFIG_SERVICE: [u8; 16] = [
    0x20, 0xfd, 0xdc, 0x1c, 0x6b, 0x54, 0x45, 0x23, 0xa8, 0xdd, 0x72, 0x8b, 0x79, 0xf7, 0x52, 0x5f,
];
/// キー設定キャラクタリスティック（同 characteristicUuids.config）。設定データ全体を Write する
pub const KEY_CONFIG_CHAR: [u8; 16] = [
    0xae, 0x96, 0xf2, 0xae, 0x74, 0x85, 0x4b, 0x8c, 0x8e, 0x79, 0xb3, 0x53, 0x54, 0x6a, 0x47, 0xee,
];

/// const 文脈で使える文字列比較。ファームウェア側で
/// `const _: () = assert!(str_eq("...", DEVICE_STATUS_SERVICE_STR));` のように使い、
/// マクロに直書きした UUID がここの定義とずれたらコンパイルエラーにする。
pub const fn str_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// BLE スタックの多くは 128bit UUID をリトルエンディアンのバイト列で扱うので、その変換。
pub const fn to_le(be: [u8; 16]) -> [u8; 16] {
    let mut out = [0u8; 16];
    let mut i = 0;
    while i < 16 {
        out[i] = be[15 - i];
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fmt(u: [u8; 16]) -> String {
        let h: Vec<String> = u.iter().map(|b| format!("{b:02x}")).collect();
        let h = h.concat();
        format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
    }

    #[test]
    fn uuid_strings_match_web_app() {
        // web/battery-viewer.html に書いている文字列と一致していること
        assert_eq!(fmt(DEVICE_STATUS_SERVICE), "bf1d0100-2636-4e4e-a2e0-59738c3c70f4");
        assert_eq!(fmt(ADC_MILLIVOLTS_CHAR), "bf1d0101-2636-4e4e-a2e0-59738c3c70f4");
        assert_eq!(fmt(ADC_RAW_CHAR), "bf1d0102-2636-4e4e-a2e0-59738c3c70f4");
        assert_eq!(fmt(DEVICE_STATUS_SERVICE), DEVICE_STATUS_SERVICE_STR);
        assert_eq!(fmt(ADC_MILLIVOLTS_CHAR), ADC_MILLIVOLTS_CHAR_STR);
        assert_eq!(fmt(ADC_RAW_CHAR), ADC_RAW_CHAR_STR);
        assert!(str_eq(ADC_RAW_CHAR_STR, "bf1d0102-2636-4e4e-a2e0-59738c3c70f4"));
        assert!(!str_eq(ADC_RAW_CHAR_STR, ADC_MILLIVOLTS_CHAR_STR));
    }

    #[test]
    fn key_config_uuids_match_sh_config() {
        // sh-config の src/models/KeyConfigService.ts と同じ値
        assert_eq!(fmt(KEY_CONFIG_SERVICE), "20FDDC1C-6B54-4523-A8DD-728B79F7525F".to_lowercase());
        assert_eq!(fmt(KEY_CONFIG_CHAR), "AE96F2AE-7485-4B8C-8E79-B353546A47EE".to_lowercase());
        // C++ 版（KeyConfigService.cpp）のリトルエンディアンの配列と同じ
        assert_eq!(to_le(KEY_CONFIG_SERVICE)[..4], [0x5F, 0x52, 0xF7, 0x79]);
        assert_eq!(to_le(KEY_CONFIG_CHAR)[..4], [0xEE, 0x47, 0x6A, 0x54]);
    }

    #[test]
    fn le_roundtrip() {
        assert_eq!(to_le(to_le(DEVICE_STATUS_SERVICE)), DEVICE_STATUS_SERVICE);
        assert_eq!(to_le(DEVICE_STATUS_SERVICE)[15], 0xbf);
    }
}
