//! ペアリング情報（nRF 版）をフラッシュに保存するときの形式。
//!
//! | 項目 | バイト数 |
//! |---|---|
//! | 版 | 1 |
//! | ediv（LE）、rand | 2 + 8 |
//! | LTK（暗号鍵）、鍵のフラグ | 16 + 1 |
//! | 相手の IRK、アドレス種別、アドレス | 16 + 1 + 6 |
//! | こちらが名乗っていたアドレス種別、アドレス（版 2 から） | 1 + 6 |
//! | sys_attrs（通知の購読状態など）の長さ、本体 | 1 + 0〜64 |
//!
//! 版 1（v0.1.0 まで）で保存したものも読める。読めなくすると、利用者がペアリングし直すことになる。

use heapless::Vec;

/// 通知の購読状態などを保存する領域の大きさ（HID サービスの CCCD 数個分 + CRC）
pub const SYS_ATTRS_MAX: usize = 64;
/// 保存形式の最大長
pub const SERIALIZED_MAX: usize = 1 + 10 + 17 + 23 + 7 + 1 + SYS_ATTRS_MAX;

const VERSION_1: u8 = 1;
const VERSION_2: u8 = 2;

/// BLE アドレス。`flags` は nrf-softdevice の `Address::flags`（種別など）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawAddress {
    pub flags: u8,
    pub bytes: [u8; 6],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BondRecord {
    pub ediv: u16,
    pub rand: [u8; 8],
    pub ltk: [u8; 16],
    pub key_flags: u8,
    pub peer_irk: [u8; 16],
    pub peer_addr: RawAddress,
    /// ペアリングしたときにこちらが名乗っていたアドレス。相手はこのアドレスを探してつなぎに来る。
    /// None は版 1 の記録で、チップ固有のアドレスを使っていた
    pub own_addr: Option<RawAddress>,
    pub sys_attrs: Vec<u8, SYS_ATTRS_MAX>,
}

impl BondRecord {
    /// `own_addr` が None なら版 1、あれば版 2 で書く
    pub fn serialize(&self) -> Vec<u8, SERIALIZED_MAX> {
        let mut out = Vec::new();
        // 最大長の分だけ確保してあるので、必ず収まる
        let mut put = |bytes: &[u8]| out.extend_from_slice(bytes).unwrap_or_default();
        put(&[if self.own_addr.is_some() { VERSION_2 } else { VERSION_1 }]);
        put(&self.ediv.to_le_bytes());
        put(&self.rand);
        put(&self.ltk);
        put(&[self.key_flags]);
        put(&self.peer_irk);
        put(&[self.peer_addr.flags]);
        put(&self.peer_addr.bytes);
        if let Some(own) = &self.own_addr {
            put(&[own.flags]);
            put(&own.bytes);
        }
        put(&[self.sys_attrs.len() as u8]);
        put(&self.sys_attrs);
        out
    }

    /// 知らない版や、途中で切れたデータなら None
    pub fn parse(data: &[u8]) -> Option<Self> {
        let mut r = Reader(data);
        let version = r.u8()?;
        if version != VERSION_1 && version != VERSION_2 {
            return None;
        }
        // Rust メモ: 構造体の各項目は書いた順に評価されるので、読む順番は保存形式の順と同じになる
        Some(Self {
            ediv: u16::from_le_bytes(r.take()?),
            rand: r.take()?,
            ltk: r.take()?,
            key_flags: r.u8()?,
            peer_irk: r.take()?,
            peer_addr: r.address()?,
            own_addr: if version == VERSION_2 { Some(r.address()?) } else { None },
            sys_attrs: {
                let len = r.u8()? as usize;
                Vec::from_slice(r.0.get(..len)?).ok()?
            },
        })
    }
}

/// まだ読んでいない部分を持つ
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    // Rust メモ: `const N: usize` は「長さ」を型の引数として受け取る書き方。呼び出し側が必要とする
    // 配列の長さから、コンパイラが N を決める
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take::<1>().map(|[v]| v)
    }

    fn address(&mut self) -> Option<RawAddress> {
        Some(RawAddress { flags: self.u8()?, bytes: self.take()? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(own_addr: Option<RawAddress>, sys_attrs: &[u8]) -> BondRecord {
        BondRecord {
            ediv: 0x1234,
            rand: [1, 2, 3, 4, 5, 6, 7, 8],
            ltk: [0x11; 16],
            key_flags: 0x05,
            peer_irk: [0x22; 16],
            peer_addr: RawAddress { flags: 0x02, bytes: [0x31, 0x32, 0x33, 0x34, 0x35, 0x36] },
            own_addr,
            sys_attrs: Vec::from_slice(sys_attrs).unwrap(),
        }
    }

    const OWN: RawAddress = RawAddress { flags: 0x02, bytes: [0x41, 0x42, 0x43, 0x44, 0x45, 0xc6] };

    /// v0.1.0 が書いたのと同じ並びのデータ
    fn version_1_bytes() -> std::vec::Vec<u8> {
        let mut v = vec![1, 0x34, 0x12, 1, 2, 3, 4, 5, 6, 7, 8];
        v.extend([0x11; 16]);
        v.push(0x05);
        v.extend([0x22; 16]);
        v.extend([0x02, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36]);
        v.extend([3, 0xa1, 0xa2, 0xa3]);
        v
    }

    #[test]
    fn reads_records_saved_by_v0_1_0() {
        assert_eq!(BondRecord::parse(&version_1_bytes()), Some(record(None, &[0xa1, 0xa2, 0xa3])));
    }

    #[test]
    fn round_trip() {
        for own in [None, Some(OWN)] {
            for sys_attrs in [&[][..], &[7; 10], &[9; SYS_ATTRS_MAX]] {
                let r = record(own, sys_attrs);
                assert_eq!(BondRecord::parse(&r.serialize()), Some(r));
            }
        }
        assert_eq!(record(Some(OWN), &[9; SYS_ATTRS_MAX]).serialize().len(), SERIALIZED_MAX);
    }

    #[test]
    fn rejects_broken_data() {
        for bytes in [version_1_bytes(), record(Some(OWN), &[1, 2]).serialize().to_vec()] {
            for len in 0..bytes.len() {
                assert_eq!(BondRecord::parse(&bytes[..len]), None, "{len} バイトで切れている");
            }
        }
        let mut unknown = version_1_bytes();
        unknown[0] = 3;
        assert_eq!(BondRecord::parse(&unknown), None);
    }
}
