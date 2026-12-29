//! 前身の C++ 版ファームウェア（docs/cpp-differences.md）の SHConfig と同じ結果になるかを確かめる。
//!
//! `fixtures/config_cases.txt` の各設定バイナリを Rust 版で読み、[`ConfigDump`]（C++ 版の ToString と同じ形式）の
//! 出力を、C++ 版で作った `fixtures/config_expected.txt` と比べる。期待値の作り方は `tools/cpp-oracle/run.sh`。

use shared::config::{Config, KeypadId};
use shared::config_dump::ConfigDump;
use shared::hid_config::config_error_code;

const CASES: &str = include_str!("fixtures/config_cases.txt");
const EXPECTED: &str = include_str!("fixtures/config_expected.txt");

fn run_case(line: &str) -> String {
    let mut words = line.split_whitespace();
    let name = words.next().unwrap();
    let allowed = words.next().unwrap();
    let mut out = format!("== {name}\r\n");

    if allowed == "default" {
        out += &ConfigDump(&Config::default_for(KeypadId::ShControllerNrf52XiaoL)).to_string();
        return out;
    }

    let ids: Vec<KeypadId> =
        allowed.split(',').map(|id| KeypadId::from_u16(u16::from_str_radix(id, 16).unwrap()).unwrap()).collect();
    let data: Vec<u8> = words.map(|b| u8::from_str_radix(b, 16).unwrap()).collect();

    match Config::parse(&data, &ids) {
        Ok(config) => out += &ConfigDump(&config).to_string(),
        Err(e) => out += &format!("error {}\r\n", config_error_code(e)),
    }
    out
}

#[test]
fn matches_cpp_to_string() {
    let actual: String = CASES.lines().filter(|l| !l.is_empty() && !l.starts_with('#')).map(run_case).collect();

    // ケースごとに分けて比べ、どのケースがずれたか分かるようにする
    let split = |s: &str| -> Vec<String> { s.split("== ").filter(|c| !c.is_empty()).map(str::to_owned).collect() };
    let (actual, expected) = (split(&actual), split(EXPECTED));
    assert_eq!(actual.len(), expected.len(), "ケース数が違う。run.sh で期待値を作り直したか確認する");
    for (a, e) in actual.iter().zip(&expected) {
        assert_eq!(a, e);
    }
}
