//! 設定のフラッシュへの保存（C++ 版と同じ場所・同じ形式）。
//!
//! フラッシュ先頭から 0x1F0000 の 4KB に `shared::config_image` の形式で書く。C++ 版と同じなので、
//! ファームウェアを C++ 版と入れ替えても設定が残る（C++ 版に戻した場合、240 バイトを超える設定は C++ 版の制限で読めない）。
//!
//! 書き込み中はフラッシュから命令を読めないため、embassy-rp が割り込みを止めて RAM 上のコードで書く。
//! その間（4KB の消去で数十 ms）は USB も応答しないが、ホストは待ってくれる。

use defmt::{info, warn};
use embassy_rp::Peri;
use embassy_rp::flash::{Blocking, ERASE_SIZE, Flash};
use embassy_rp::peripherals::FLASH;
use shared::config::{Config, KeypadId};
use shared::config_image::{self, IMAGE_SIZE};

/// XIAO RP2040 のフラッシュの大きさ
pub const FLASH_SIZE: usize = 2 * 1024 * 1024;
/// 設定を置く場所（フラッシュ先頭からのオフセット）。memory.x と C++ 版の `SETTING_AREA_OFFSET` と同じ
pub const CONFIG_OFFSET: u32 = 0x1F_0000;

/// この基板で受け付ける設定のキーパッド ID（C++ 版 RP2040 と同じ。ジャイロ付きは受け付けない）
pub const VALID_KEYPADS: &[KeypadId] = &[KeypadId::ShControllerNrf52XiaoR, KeypadId::ShControllerNrf52XiaoL];

/// 設定が無いときの機種（C++ 版と同じく左手用）
pub const DEFAULT_KEYPAD: KeypadId = KeypadId::ShControllerNrf52XiaoL;

pub struct Storage {
    flash: Flash<'static, FLASH, Blocking, FLASH_SIZE>,
}

#[derive(Clone, Copy, defmt::Format)]
pub enum SaveError {
    TooLarge,
    Flash,
}

impl Storage {
    pub fn new(flash: Peri<'static, FLASH>) -> Self {
        Self { flash: Flash::new_blocking(flash) }
    }

    /// フラッシュチップの固有 ID（USB のシリアル番号に使う。C++ 版の `pico_get_unique_board_id_string` と同じ値）
    pub fn unique_id(&mut self) -> [u8; 8] {
        let mut id = [0u8; 8];
        if self.flash.blocking_unique_id(&mut id).is_err() {
            warn!("flash: unique id read failed");
        }
        id
    }

    /// 保存されている設定を読む。無いか読めなければ既定の設定
    pub fn load_config(&mut self) -> Config {
        let mut image = [0u8; IMAGE_SIZE];
        if self.flash.blocking_read(CONFIG_OFFSET, &mut image).is_err() {
            warn!("flash: read failed, using default config");
            return Config::default_for(DEFAULT_KEYPAD);
        }
        let Some(bytes) = config_image::config_bytes(&image) else {
            info!("no saved config, using default");
            return Config::default_for(DEFAULT_KEYPAD);
        };
        match Config::parse(bytes, VALID_KEYPADS) {
            Ok(config) => config,
            Err(e) => {
                warn!("saved config is invalid ({}), using default", e);
                Config::default_for(DEFAULT_KEYPAD)
            }
        }
    }

    /// 設定を保存する（検証は呼び出し側で済ませておく）
    pub fn save_config(&mut self, data: &[u8]) -> Result<(), SaveError> {
        let image = config_image::build_image(data).map_err(|_| SaveError::TooLarge)?;
        self.flash.blocking_erase(CONFIG_OFFSET, CONFIG_OFFSET + ERASE_SIZE as u32).map_err(|_| SaveError::Flash)?;
        self.flash.blocking_write(CONFIG_OFFSET, &image).map_err(|_| SaveError::Flash)?;
        Ok(())
    }

    /// フラッシュの任意の場所を読む（DumpFlash 用）
    pub fn read(&mut self, offset: u32, out: &mut [u8]) -> bool {
        self.flash.blocking_read(offset, out).is_ok()
    }
}
