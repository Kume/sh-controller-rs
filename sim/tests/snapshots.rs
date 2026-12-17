//! `recordings/*.shrec.json` をすべて再生し、出たキーをスナップショットと比べる。
//!
//! 処理ロジックを変えて結果が変わると、このテストが失敗する。
//! `cargo insta review` で録画ごとの差分を見て、意図どおりなら承認する
//! （cargo-insta が無ければ `cargo install cargo-insta`）。
//! 承認したスナップショットは `sim/tests/snapshots/` にあり、git で差分が残る。

use sim::{Recording, SimOptions};

#[test]
fn recordings() {
    insta::glob!("../../recordings", "*.shrec.json", |path| {
        let text = std::fs::read_to_string(path).unwrap();
        let rec = Recording::from_json(&text).unwrap();
        let options = SimOptions::default();
        let result = sim::simulate(&rec, &options).unwrap();
        insta::assert_snapshot!(sim::snapshot::render(&rec, &options, &result));
    });
}
