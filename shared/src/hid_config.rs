//! USB 版（RP2040）の設定用 HID レポート（レポート ID 0x66）のやり取り。
//!
//! sh-config の `src/models/KeyConfigHidService.ts` と、C++ 版 RP2040 ファームウェアの `Hid.cpp` に合わせている。
//! **番号や並びは変えない**（既存の sh-config からそのまま設定を書き込めるようにするため）。
//!
//! どちら向きも 20 バイト固定（先頭のレポート ID を含めると 21 バイト）。
//!
//! ホスト → デバイス:
//!
//! | `[0]` 要求 | 続き |
//! |---|---|
//! | 0 Echo | 受け取った 20 バイトをそのまま返す |
//! | 1 DumpFlash | `[1..3]` ブロック番号（LE、4KB 単位）。中身を 16 進の文字列にして DebugMessage で返す |
//! | 2 SaveSettings | `[1]` = 1 ヘッダー: `[2..4]` 全体のサイズ（LE） / `[1]` = 0 データ: `[2]` 連番、`[4..20]` 16 バイト |
//! | 3 ShowSettings | 今の設定を文字列にして DebugMessage で返す |
//!
//! デバイス → ホスト:
//!
//! | `[0]` 応答 | 続き |
//! |---|---|
//! | 0 Echo | — |
//! | 1 DebugMessage | `[1]` = 続きがあれば 1、`[4..20]` 文字列 16 バイト |
//! | 2 SaveSettingsReply | `[1]` 結果（[`SettingReply`]）、`[2]` エラーコード |
//!
//! sh-config は SaveSettings の各パケットのあと、PacketReceived の応答が来るまで次を送らない（1 秒で諦める）。
//! USB の処理（embassy-usb）はボードごとのファームウェア側で行い、ここでは中身の解釈だけをする。

use core::fmt;

use crate::config::{ConfigError, MAX_CONFIG_SIZE};

/// 設定用レポートのレポート ID
pub const REPORT_ID: u8 = 0x66;
/// 設定用レポートの大きさ（レポート ID を除く）
pub const REPORT_SIZE: usize = 20;
/// SaveSettings のデータ 1 パケットに入る設定のバイト数
pub const CHUNK_SIZE: usize = 16;
/// DebugMessage 1 パケットに入る文字列のバイト数
pub const DEBUG_CHUNK_SIZE: usize = 16;

pub type Report = [u8; REPORT_SIZE];

/// ホストからの要求
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum Request {
    /// そのまま返す（中身はレポート ID を除いた 20 バイト）
    Echo(Report),
    /// フラッシュの `block` 番目の 4KB を 16 進で返す
    DumpFlash { block: u16 },
    /// 設定の書き込み開始。`size` バイトの設定が続く
    SaveSettingsHeader { size: u16 },
    /// 設定の `sequence` 番目の 16 バイト
    SaveSettingsData { sequence: u8, chunk: [u8; CHUNK_SIZE] },
    ShowSettings,
}

impl Request {
    /// OUT レポートを解釈する。`raw` は先頭のレポート ID を含めた 21 バイト。
    ///
    /// 大きさが違うもの、レポート ID が 0x66 でないもの（キーボードの LED 用レポートなど）、
    /// 知らない要求は `None`（C++ 版と同じく無視する）。
    pub fn parse(raw: &[u8]) -> Option<Self> {
        if raw.len() != REPORT_SIZE + 1 || raw[0] != REPORT_ID {
            return None;
        }
        let body = &raw[1..];
        Some(match body[0] {
            0 => {
                let mut report = [0; REPORT_SIZE];
                report.copy_from_slice(body);
                Self::Echo(report)
            }
            1 => Self::DumpFlash { block: u16::from_le_bytes([body[1], body[2]]) },
            2 => match body[1] {
                1 => Self::SaveSettingsHeader { size: u16::from_le_bytes([body[2], body[3]]) },
                0 => {
                    let mut chunk = [0; CHUNK_SIZE];
                    chunk.copy_from_slice(&body[4..4 + CHUNK_SIZE]);
                    Self::SaveSettingsData { sequence: body[2], chunk }
                }
                _ => return None,
            },
            3 => Self::ShowSettings,
            _ => return None,
        })
    }
}

/// SaveSettingsReply の結果（値は sh-config の `SettingReplyType` と同じ）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
#[repr(u8)]
pub enum SettingReply {
    None = 0,
    InvalidState = 1,
    PacketReceived = 2,
    Complete = 3,
    InvalidPacketData = 4,
    InvalidPacketOrder = 5,
    InvalidSetting = 6,
    Unknown = 7,
}

/// SaveSettingsReply のレポート
pub fn save_reply(reply: SettingReply, error_code: u8) -> Report {
    let mut report = [0; REPORT_SIZE];
    report[0] = 2;
    report[1] = reply as u8;
    report[2] = error_code;
    report
}

/// 設定が読めなかったときに SaveSettingsReply で返すエラーコード。
/// 2〜4 は C++ 版の `SHConfig::Error` と同じ番号。5 以降は Rust 版で足したもの
pub fn config_error_code(error: ConfigError) -> u8 {
    match error {
        ConfigError::UnknownVersion(_) => 2,
        ConfigError::UnknownKeypadId(_) => 3,
        ConfigError::InvalidButtonBlock(_) => 4,
        ConfigError::InvalidStickBlock(_) => 5,
        ConfigError::Truncated => 6,
    }
}

/// DumpFlash で受け付けるブロック番号の最大（C++ 版と同じ。2MB のフラッシュの 4KB ブロック）
pub const MAX_DUMP_BLOCK: u16 = 0x01ff;
/// DumpFlash の 1 ブロックの大きさ
pub const DUMP_BLOCK_SIZE: usize = 0x1000;

/// DumpFlash の応答の文字列（C++ 版の `DumpFlash` と同じ形式。16 進は 2 桁に満たないと空白で埋める）
pub fn write_flash_dump(out: &mut impl fmt::Write, block: u16, data: &[u8]) -> fmt::Result {
    writeln!(out, "Flash Dump block={}", block)?;
    for row in data.chunks(16) {
        for byte in row {
            write!(out, "{:>2x} ", byte)?;
        }
        out.write_str("\n")?;
    }
    Ok(())
}

/// DumpFlash のブロック番号が範囲外のときの文字列（C++ 版と同じ）
pub fn write_invalid_block(out: &mut impl fmt::Write, block: u16) -> fmt::Result {
    writeln!(out, "Invalid block number. {}", block)
}

/// Echo の応答（受け取った 20 バイトをそのまま返す。先頭は要求の番号 0 なので応答の番号 0 と同じ）
pub fn echo_reply(request: &Report) -> Report {
    *request
}

/// 文字列を DebugMessage のレポートに分ける。
///
/// 空の文字列でも 1 つ（続きなし）は返す。C++ 版は空の文字列のときは何も送らなかったが、
/// sh-config 側は 1 つ受け取って空文字列を表示するだけなので影響はない。
///
/// Rust メモ: `impl Iterator<Item = Report>` は「Report を順に返す何か」を返すという意味（具体的な型は隠す）。
/// TypeScript のジェネレーター関数の戻り値に近い。呼び出し側は `for report in debug_message(...)` で使う。
pub fn debug_message(message: &[u8]) -> impl Iterator<Item = Report> + '_ {
    let count = message.len().div_ceil(DEBUG_CHUNK_SIZE).max(1);
    (0..count).map(move |i| {
        let start = i * DEBUG_CHUNK_SIZE;
        let end = (start + DEBUG_CHUNK_SIZE).min(message.len());
        let mut report = [0; REPORT_SIZE];
        report[0] = 1;
        report[1] = if i + 1 < count { 1 } else { 0 };
        report[REPORT_SIZE - DEBUG_CHUNK_SIZE..REPORT_SIZE - DEBUG_CHUNK_SIZE + (end - start)]
            .copy_from_slice(&message[start..end]);
        report
    })
}

/// データパケットを受け取った結果
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum DataOutcome {
    /// この応答を返す（まだ続きがある、またはエラー）
    Reply(SettingReply),
    /// 最後まで受け取った。[`SettingsReceiver::data`] の先頭からこの長さが設定。
    /// 呼び出し側で検証・保存して、Complete / InvalidSetting / Unknown を返す
    Complete(usize),
}

/// 分割して送られてくる設定を組み立てる。C++ 版 `Hid.cpp` の SaveSettings の処理と同じ規則。
pub struct SettingsReceiver {
    buffer: [u8; MAX_CONFIG_SIZE],
    /// 受け取る予定のサイズ。0 なら受信中ではない
    size: usize,
    received_chunks: usize,
}

impl Default for SettingsReceiver {
    fn default() -> Self {
        Self::new()
    }
}

impl SettingsReceiver {
    pub const fn new() -> Self {
        Self { buffer: [0; MAX_CONFIG_SIZE], size: 0, received_chunks: 0 }
    }

    fn reset(&mut self) {
        self.size = 0;
        self.received_chunks = 0;
    }

    /// ヘッダーを受け取った
    pub fn header(&mut self, size: u16) -> SettingReply {
        if self.size != 0 || self.received_chunks != 0 {
            // 受信の途中で新しいヘッダーが来た。C++ 版と同じく、受信を取りやめてエラーを返す
            self.reset();
            return SettingReply::InvalidState;
        }
        let size = size as usize;
        if size == 0 || size > MAX_CONFIG_SIZE {
            return SettingReply::InvalidPacketData;
        }
        self.size = size;
        SettingReply::PacketReceived
    }

    /// データパケットを受け取った
    pub fn data(&mut self, sequence: u8, chunk: &[u8; CHUNK_SIZE]) -> DataOutcome {
        if self.size == 0 {
            return DataOutcome::Reply(SettingReply::InvalidState);
        }
        if sequence as usize != self.received_chunks {
            self.reset();
            return DataOutcome::Reply(SettingReply::InvalidPacketOrder);
        }
        // サイズは 512 以下で、受け取り終わったら止まるので、ここで範囲を超えることはない
        let start = self.received_chunks * CHUNK_SIZE;
        let end = (start + CHUNK_SIZE).min(MAX_CONFIG_SIZE);
        self.buffer[start..end].copy_from_slice(&chunk[..end - start]);
        self.received_chunks += 1;
        if self.received_chunks * CHUNK_SIZE >= self.size {
            let size = self.size;
            self.reset();
            DataOutcome::Complete(size)
        } else {
            DataOutcome::Reply(SettingReply::PacketReceived)
        }
    }

    /// 受け取ったデータ（[`DataOutcome::Complete`] の長さまでが設定）
    pub fn data_buffer(&self) -> &[u8; MAX_CONFIG_SIZE] {
        &self.buffer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// sh-config の `shConfigToHIDPackets` と同じ分け方でパケットを作る（先頭にレポート ID を付ける）
    fn packets(config: &[u8]) -> Vec<[u8; REPORT_SIZE + 1]> {
        let mut out = Vec::new();
        let mut header = [0u8; REPORT_SIZE + 1];
        header[0] = REPORT_ID;
        header[1] = 2;
        header[2] = 1;
        header[3..5].copy_from_slice(&(config.len() as u16).to_le_bytes());
        out.push(header);
        for (i, chunk) in config.chunks(16).enumerate() {
            let mut p = [0u8; REPORT_SIZE + 1];
            p[0] = REPORT_ID;
            p[1] = 2;
            p[2] = 0;
            p[3] = i as u8;
            p[5..5 + chunk.len()].copy_from_slice(chunk);
            out.push(p);
        }
        out
    }

    fn receive_all(receiver: &mut SettingsReceiver, config: &[u8]) -> Vec<DataOutcome> {
        let mut results = Vec::new();
        for p in packets(config) {
            match Request::parse(&p).unwrap() {
                Request::SaveSettingsHeader { size } => results.push(DataOutcome::Reply(receiver.header(size))),
                Request::SaveSettingsData { sequence, chunk } => results.push(receiver.data(sequence, &chunk)),
                other => panic!("unexpected {other:?}"),
            }
        }
        results
    }

    #[test]
    fn receives_config_like_sh_config_sends() {
        let config: Vec<u8> = (0..40u8).collect();
        let mut receiver = SettingsReceiver::new();
        let results = receive_all(&mut receiver, &config);
        assert_eq!(
            results,
            [
                DataOutcome::Reply(SettingReply::PacketReceived),
                DataOutcome::Reply(SettingReply::PacketReceived),
                DataOutcome::Reply(SettingReply::PacketReceived),
                DataOutcome::Complete(40),
            ]
        );
        assert_eq!(&receiver.data_buffer()[..40], &config[..]);

        // 続けてもう一度送れる
        let results = receive_all(&mut receiver, &[9; 16]);
        assert_eq!(results.last(), Some(&DataOutcome::Complete(16)));
    }

    #[test]
    fn max_size() {
        let config = [0xab; MAX_CONFIG_SIZE];
        let mut receiver = SettingsReceiver::new();
        let results = receive_all(&mut receiver, &config);
        assert_eq!(results.last(), Some(&DataOutcome::Complete(MAX_CONFIG_SIZE)));
        assert_eq!(receiver.data_buffer(), &config);
    }

    #[test]
    fn rejects_bad_sizes_and_order() {
        let mut receiver = SettingsReceiver::new();
        assert_eq!(receiver.header(0), SettingReply::InvalidPacketData);
        assert_eq!(receiver.header(513), SettingReply::InvalidPacketData);
        assert_eq!(receiver.data(0, &[0; 16]), DataOutcome::Reply(SettingReply::InvalidState));

        assert_eq!(receiver.header(32), SettingReply::PacketReceived);
        assert_eq!(receiver.data(1, &[0; 16]), DataOutcome::Reply(SettingReply::InvalidPacketOrder));
        // 順番違いのあとは最初からやり直し
        assert_eq!(receiver.data(0, &[0; 16]), DataOutcome::Reply(SettingReply::InvalidState));

        assert_eq!(receiver.header(32), SettingReply::PacketReceived);
        assert_eq!(receiver.header(32), SettingReply::InvalidState);
        assert_eq!(receiver.header(32), SettingReply::PacketReceived);
    }

    #[test]
    fn parses_requests() {
        let mut raw = [0u8; 21];
        raw[0] = REPORT_ID;
        raw[1] = 1;
        raw[2] = 0xf0;
        raw[3] = 0x01;
        assert_eq!(Request::parse(&raw), Some(Request::DumpFlash { block: 0x1f0 }));
        raw[1] = 3;
        assert_eq!(Request::parse(&raw), Some(Request::ShowSettings));
        raw[1] = 0;
        raw[5] = 7;
        let Some(Request::Echo(body)) = Request::parse(&raw) else { panic!() };
        assert_eq!(echo_reply(&body)[4], 7);
        // キーボードの LED（レポート ID 1、2 バイト）は無視する
        assert_eq!(Request::parse(&[1, 0x02]), None);
        raw[0] = 1;
        assert_eq!(Request::parse(&raw), None);
    }

    #[test]
    fn splits_debug_message() {
        let reports: Vec<Report> = debug_message(b"0123456789abcdefXYZ").collect();
        assert_eq!(reports.len(), 2);
        assert_eq!(reports[0][..2], [1, 1]);
        assert_eq!(&reports[0][4..], b"0123456789abcdef");
        assert_eq!(reports[1][..2], [1, 0]);
        assert_eq!(&reports[1][4..7], b"XYZ");
        assert_eq!(reports[1][7], 0);

        let reports: Vec<Report> = debug_message(b"").collect();
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0][1], 0);
    }

    #[test]
    fn flash_dump_format() {
        let mut s = String::new();
        write_flash_dump(&mut s, 3, &[0x0a, 0xff, 0, 0x10]).unwrap();
        assert_eq!(s, "Flash Dump block=3\n a ff  0 10 \n");
    }

    #[test]
    fn save_reply_layout() {
        assert_eq!(save_reply(SettingReply::InvalidSetting, 3)[..3], [2, 6, 3]);
    }
}
