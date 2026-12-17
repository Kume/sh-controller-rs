//! 再生結果を、差分が読みやすいテキストにする。
//!
//! 1 行 1 キー。時刻と seq とキー名を並べるので、ロジックを変えたときに
//! 「キーが 1 つ減った」「3 tick 遅れた」が差分でそのまま読める。

use std::collections::BTreeMap;
use std::fmt::Write;

use crate::keyname::key_label;
use crate::{Recording, SimOptions, SimResult};

pub fn render(rec: &Recording, options: &SimOptions, result: &SimResult) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# title: {}", rec.meta.title);
    let _ = writeln!(out, "# config: {}", options.config.as_deref().unwrap_or(&rec.config));
    if !options.params.is_empty() || options.time_span != Default::default() || options.gaps != Default::default() {
        let _ = writeln!(
            out,
            "# options: params={:?} timeSpan={:?} gaps={:?}",
            result.params, options.time_span, options.gaps
        );
    }
    let _ = writeln!(out, "# samples: {} ticks: {}", rec.samples.seq.len(), result.trace.seq.len());

    let t0 = rec.samples.t_us.first().copied().unwrap_or(0);
    let seconds = |t_us: u32| t_us.wrapping_sub(t0) as f64 / 1e6;

    // 目印とキーを seq の順に混ぜて並べる（同じ seq なら目印が先）
    let mut marks = rec.marks.iter().peekable();
    let mut pressed: BTreeMap<String, usize> = BTreeMap::new();
    for k in &result.keys {
        while let Some(m) = marks.next_if(|m| m.seq <= k.seq) {
            let _ = writeln!(out, "  -------  seq={:<5}  mark    {}", m.seq, m.label);
        }
        if k.is_release() {
            let _ = writeln!(out, "  {:7.3}s seq={:<5}  release", seconds(k.t_us), k.seq);
        } else {
            let label = key_label(k.modifier, k.key);
            let _ = writeln!(out, "  {:7.3}s seq={:<5}  press   {}", seconds(k.t_us), k.seq, label);
            *pressed.entry(label).or_default() += 1;
        }
    }
    for m in marks {
        let _ = writeln!(out, "  -------  seq={:<5}  mark    {}", m.seq, m.label);
    }

    let presses: Vec<String> = pressed.iter().map(|(label, n)| format!("{label} x{n}")).collect();
    let _ = writeln!(
        out,
        "# summary: {} presses ({})",
        pressed.values().sum::<usize>(),
        if presses.is_empty() { "none".into() } else { presses.join(", ") }
    );
    for g in &result.gaps {
        let _ = writeln!(out, "# gap: {} ticks missing after seq={}", g.missing, g.after_seq);
    }
    if let Some(m) = &result.device_output_match {
        let _ = writeln!(
            out,
            "# device output: {}",
            if m.matches { "matches".to_string() } else { format!("differs at key #{}", m.first_difference.unwrap_or(0)) }
        );
    }
    out
}
