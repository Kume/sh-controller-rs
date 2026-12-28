//! 本体の RGB LED。
//!
//! XIAO RP2040 の RGB LED: 赤 GPIO17 / 緑 GPIO16 / 青 GPIO25（いずれも LOW で点灯）。
//!
//! C++ 版と同じく、起動時に消してそのまま点けない（電源が入っていることは電源 LED で分かるため）。
//! 例外として、異常停止（panic）したときだけ赤を速く点滅させ続ける。
//! 基板上のもう 1 つの LED（NeoPixel、GPIO12）は使わない。

use embassy_rp::Peri;
use embassy_rp::gpio::{Level, Output};
use embassy_rp::peripherals::{PIN_16, PIN_17, PIN_25};

/// Rust メモ: 名前が `_` で始まるフィールドは「読まないけれど持っておく」ことを表し、
/// 未使用の警告が出なくなる。緑と青は消灯を保つためだけに持っている。
pub struct Leds {
    red: Output<'static>,
    _green: Output<'static>,
    _blue: Output<'static>,
}

impl Leds {
    /// 3 色とも消した状態で初期化する
    ///
    /// Rust メモ: 戻り値の `Leds` を捨てると、ピンの設定が戻って LED の状態が不定になる。
    /// 呼び出し側でプログラムが終わるまで持っておく。
    pub fn new(
        red: Peri<'static, PIN_17>,
        green: Peri<'static, PIN_16>,
        blue: Peri<'static, PIN_25>,
    ) -> Self {
        // HIGH = 消灯
        Self {
            red: Output::new(red, Level::High),
            _green: Output::new(green, Level::High),
            _blue: Output::new(blue, Level::High),
        }
    }
}

/// panic 時に呼ばれる。赤を速く点滅させ続ける（戻らない）
///
/// panic 中は executor もタイマーも当てにできないので、ピンを直接取り直してビジーループで点滅させる。
pub fn panic_blink() -> ! {
    // SAFETY: panic 後は他のコードが LED ピンを使うことはない
    let (r, g, b) = unsafe { (PIN_17::steal(), PIN_16::steal(), PIN_25::steal()) };
    let mut leds = Leds::new(r, g, b);
    const CYCLES_100MS: u32 = 125_000_000 / 10; // CPU 125MHz
    loop {
        leds.red.set_low();
        cortex_m::asm::delay(CYCLES_100MS);
        leds.red.set_high();
        cortex_m::asm::delay(CYCLES_100MS);
    }
}
