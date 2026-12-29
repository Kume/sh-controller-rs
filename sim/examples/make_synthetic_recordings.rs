//! テスト用の合成録画を `recordings/` に作る。
//!
//! 実機の録画がまだ無い間の、スナップショットテストの土台。
//! 動きは手で決めた関数で、ノイズは固定の乱数列なので、何度実行しても同じファイルになる。
//!
//! 実行: `cargo run -p sim --example make_synthetic_recordings`

use std::f32::consts::PI;
use std::path::Path;

use sim::recording::{FORMAT_NAME, FORMAT_VERSION, GyroMeta, Mark, Meta, Recording, Samples};

/// shared/src/controller.rs のテストと同じ設定（sh-config の encodeSHConfig で生成）。
/// 右手用 (Sense)。R(0)・L(1) が組み合わせボタン。
/// - 組み合わせなし: Z(2) = ジャイロ回転（軸ロック、x 8 分割 -/=、z 32 分割 Ctrl+Z/C）、スティック = 回転 16 分割（[ / Shift+]）
/// - L: スティック = 8 方向
/// - R: 上3(7) = ジェスチャー（x 正 = A、z 負 = Alt+B）
const COMBO: &[u8] = &[
    1, 0, 5, 0, 0, 1, 255, 3, 19, 8, 0, 32, 0, 45, 46, 1, 29, 0, 96, 65, 32, 47, 48, 1, 64, 82, 0, 4, 0, 64, 0, 5, 0, 1,
    6, 2, 3, 0, 1, 32, 128, 1, 2, 3, 4, 5, 6, 7, 8, 0,
];
/// 左手用。スティック = 4 方向（↑ / Ctrl+→ / ↓ / Alt+←）
const SIMPLE: &[u8] = &[1, 0, 4, 0, 255, 255, 255, 3, 17, 29, 32, 1, 4, 48, 161, 5, 2, 16, 64, 82, 79, 81, 80];

const TICK_HZ: f32 = 60.0;
const DPS_PER_LSB: f32 = 0.07;
/// shared の換算（300 dps = 1.0）での 1.0 に当たる生値
const LSB_PER_UNIT: f32 = 300.0 / DPS_PER_LSB;
const STICK_CENTER: f32 = 512.0;
const STICK_HALF_SPAN: f32 = 384.0;

/// 固定の擬似乱数（線形合同法）。-1.0〜1.0
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    }
}

struct Builder {
    samples: Samples,
    marks: Vec<Mark>,
    noise: Noise,
    gyro: bool,
}

/// 1 tick 分の入力（換算後の単位で指定する）
#[derive(Clone, Copy, Default)]
struct Frame {
    buttons: u16,
    /// -1.0〜1.0
    stick: (f32, f32),
    /// 300 dps = 1.0
    gyro: [f32; 3],
}

impl Builder {
    fn new(gyro: bool, seed: u32) -> Self {
        let samples = Samples { gyro: gyro.then(Vec::new), ..Samples::default() };
        Self { samples, marks: Vec::new(), noise: Noise(seed), gyro }
    }

    fn seq(&self) -> u16 {
        self.samples.seq.len() as u16
    }

    fn mark(&mut self, label: &str) {
        self.marks.push(Mark { seq: self.seq(), label: label.into() });
    }

    fn push(&mut self, f: Frame) {
        let i = self.samples.seq.len() as u32;
        let s = &mut self.samples;
        s.seq.push(i as u16);
        // 実機の tick は少し揺れる想定で ±300µs ずらす
        let jitter = (self.noise.next() * 300.0) as i32;
        s.t_us.push((i as f64 * 1e6 / TICK_HZ as f64) as u32 + 1000u32.wrapping_add_signed(jitter));
        s.buttons.push(f.buttons);
        let stick_raw = |v: f32, noise: f32| (STICK_CENTER + v * STICK_HALF_SPAN + noise * 2.0).round().clamp(0.0, 1023.0) as u16;
        let (nx, ny) = (self.noise.next(), self.noise.next());
        s.stick_x.push(stick_raw(f.stick.0, nx));
        s.stick_y.push(stick_raw(f.stick.1, ny));
        if self.gyro {
            // ジャイロのノイズは ±0.4 dps 程度
            let g = f.gyro.map(|u| (u * LSB_PER_UNIT + self.noise.next() * 6.0).round() as i16);
            s.gyro.as_mut().unwrap().push(g);
        }
    }

    fn hold(&mut self, ticks: usize, f: Frame) {
        for _ in 0..ticks {
            self.push(f);
        }
    }

    fn finish(self, title: &str, config: &[u8], keypad_id: u16, tags: &[&str]) -> Recording {
        Recording {
            format: FORMAT_NAME.into(),
            version: FORMAT_VERSION,
            meta: Meta {
                title: title.into(),
                recorded_at: None,
                source: "synthetic".into(),
                firmware: None,
                keypad_id,
                tick_hz: TICK_HZ,
                gyro: self.gyro.then(|| GyroMeta {
                    sensor: "LSM6DS3TR-C".into(),
                    range_dps: 2000.0,
                    dps_per_lsb: DPS_PER_LSB,
                    odr_hz: 416.0,
                }),
                tags: tags.iter().map(|t| t.to_string()).collect(),
            },
            config: Recording::encode_config(config),
            samples: self.samples,
            device_output: None,
            marks: self.marks,
        }
    }
}

/// 速度が滑らかに上がって下がる回転を、`ticks` tick で合計 `units_total`（300 dps × 秒）だけ行う
fn smooth_rotation(b: &mut Builder, ticks: usize, axis: usize, units_total: f32, base: Frame, cross: [f32; 3]) {
    // sin² の形の速度。合計 = units_total になるよう、平均速度 × 2 をピークにする
    let duration_s = ticks as f32 / TICK_HZ;
    let peak = units_total / duration_s * 2.0;
    for i in 0..ticks {
        let phase = (i as f32 + 0.5) / ticks as f32;
        let mut f = base;
        f.gyro = cross;
        f.gyro[axis] += peak * libm_sin2(phase * PI);
        b.push(f);
    }
}

fn libm_sin2(x: f32) -> f32 {
    let s = x.sin();
    s * s
}

const BUTTON_Z: u16 = 1 << 2;
const BUTTON_L: u16 = 1 << 1;
const BUTTON_R: u16 = 1 << 0;
const BUTTON_UP3: u16 = 1 << 7;

fn gyro_x_lock_steps() -> Recording {
    // x は 8 分割なので、1 単位（300 dps × 1 秒）回すと 8 段進む。1 段 = 0.125 単位
    let mut b = Builder::new(true, 1);
    let idle = Frame::default();
    let z = Frame { buttons: BUTTON_Z, ..idle };
    b.hold(12, idle);
    b.mark("Z を押す");
    b.hold(6, z);
    b.mark("x を 4 段分回す（z にも少し漏れる）");
    smooth_rotation(&mut b, 40, 0, 0.5, z, [0.0, 0.01, 0.03]);
    b.hold(10, z);
    b.mark("x を 2 段分戻す");
    smooth_rotation(&mut b, 30, 0, -0.25, z, [0.0, 0.0, -0.02]);
    b.hold(8, z);
    b.mark("ロック中に z を大きく回す（何も出ない想定）");
    smooth_rotation(&mut b, 30, 2, 0.2, z, [0.0; 3]);
    b.hold(6, z);
    b.mark("Z を離す");
    b.hold(10, idle);
    b.finish("ジャイロ回転ボタン: x 軸ロックで 4 段進めて 2 段戻す", COMBO, 0x0005, &["gyro", "lock-axis"])
}

fn gyro_split_point_jitter() -> Recording {
    // 分割点のすぐ手前で行ったり来たりする。ヒステリシスの効き方を見るための録画
    let mut b = Builder::new(true, 2);
    let idle = Frame::default();
    let z = Frame { buttons: BUTTON_Z, ..idle };
    b.hold(6, idle);
    b.hold(4, z);
    b.mark("x を 1 段 + 少しだけ回す");
    smooth_rotation(&mut b, 24, 0, 0.14, z, [0.0; 3]);
    for n in 0..4 {
        b.mark(&format!("分割点付近で小さく戻して進める ({})", n + 1));
        smooth_rotation(&mut b, 10, 0, -0.03, z, [0.0; 3]);
        smooth_rotation(&mut b, 10, 0, 0.03, z, [0.0; 3]);
    }
    b.mark("1.25 段を越えて戻す");
    smooth_rotation(&mut b, 24, 0, -0.17, z, [0.0; 3]);
    b.hold(6, z);
    b.hold(6, idle);
    b.finish("ジャイロ回転ボタン: 分割点付近での小刻みな揺れ", COMBO, 0x0005, &["gyro", "hysteresis"])
}

fn gyro_gesture() -> Recording {
    // 1 単位（300 dps × 1 秒）= 300 度
    let deg = |d: f32| d / 300.0;
    let mut b = Builder::new(true, 5);
    let idle = Frame::default();
    let r = Frame { buttons: BUTTON_R, ..idle };
    let gesture = Frame { buttons: BUTTON_R | BUTTON_UP3, ..idle };
    b.hold(6, idle);
    for (label, axis, angle) in [
        ("x を +45 度（A）", 0, 45.0),
        ("z を -45 度（Alt+B）", 2, -45.0),
        ("x を -45 度（設定なし）", 0, -45.0),
        ("x を +12 度（しきい値に届かない）", 0, 12.0),
    ] {
        b.hold(6, r);
        b.mark(label);
        b.hold(3, gesture);
        smooth_rotation(&mut b, 24, axis, deg(angle), gesture, [0.0; 3]);
        b.hold(12, gesture);
        b.mark("離す");
    }
    b.hold(6, idle);
    b.finish("ジャイロのジェスチャー: 向きごとのキー", COMBO, 0x0005, &["gyro", "gesture"])
}

fn stick_four_direction_sweep() -> Recording {
    let mut b = Builder::new(false, 3);
    let at = |angle: f32, r: f32| {
        // 上を 0、時計回りを正、1 周 = 1.0。左手用の補正（0.45）を打ち消す
        let raw = angle - 0.45;
        let rad = (0.25 - raw) * 2.0 * PI;
        Frame { stick: (r * rad.cos(), r * rad.sin()), ..Frame::default() }
    };
    b.hold(6, Frame::default());
    b.mark("上へゆっくり倒す（中央判定のしきい値をまたぐ）");
    for i in 0..20 {
        b.push(at(0.0, i as f32 / 19.0));
    }
    b.hold(6, at(0.0, 1.0));
    b.mark("外周に沿って時計回りに 1 周");
    for i in 0..90 {
        b.push(at(i as f32 / 90.0, 0.95));
    }
    b.mark("右と下の境目（0.375）付近で揺らす");
    for i in 0..30 {
        b.push(at(0.375 + 0.02 * (i as f32 * 0.6).sin(), 0.95));
    }
    b.mark("中央へ戻す");
    for i in 0..12 {
        b.push(at(0.375, 0.95 * (1.0 - i as f32 / 11.0)));
    }
    b.hold(6, Frame::default());
    b.finish("スティック 4 方向: 1 周と境目での揺れ", SIMPLE, 0x0004, &["stick", "four-button"])
}

fn stick_rotation_circle() -> Recording {
    let mut b = Builder::new(true, 4);
    let at = |angle: f32, buttons: u16| {
        // 右手用の補正（0.82）を打ち消す
        let raw = angle - 0.82;
        let rad = (0.25 - raw) * 2.0 * PI;
        Frame { buttons, stick: (0.95 * rad.cos(), 0.95 * rad.sin()), gyro: [0.0; 3] }
    };
    b.hold(6, Frame::default());
    b.mark("上に倒して時計回りに 1.5 周");
    for i in 0..=120 {
        b.push(at(i as f32 / 80.0, 0));
    }
    b.mark("反時計回りに半周戻す");
    for i in 0..=40 {
        b.push(at(1.5 - i as f32 / 80.0, 0));
    }
    b.hold(6, Frame::default());
    b.mark("L を押しながら 8 方向で 1 周");
    for i in 0..=64 {
        b.push(at(i as f32 / 64.0, BUTTON_L));
    }
    b.hold(6, Frame { buttons: BUTTON_L, ..Frame::default() });
    b.hold(6, Frame::default());
    b.finish("スティック回転 16 分割と、L 押しながらの 8 方向", COMBO, 0x0005, &["stick", "rotate", "combination"])
}

fn with_gap() -> Recording {
    // gyro_x_lock_steps の途中を 5 tick 抜いたもの。取りこぼし時の扱い（Hold）の確認用
    let mut rec = gyro_x_lock_steps();
    rec.meta.title = "取りこぼし 5 tick（ジャイロ回転の途中）".into();
    rec.meta.tags = vec!["gyro".into(), "gap".into()];
    let s = &mut rec.samples;
    let range = 30..35;
    s.seq.drain(range.clone());
    s.t_us.drain(range.clone());
    s.buttons.drain(range.clone());
    s.stick_x.drain(range.clone());
    s.stick_y.drain(range.clone());
    s.gyro.as_mut().unwrap().drain(range);
    rec
}

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../recordings");
    std::fs::create_dir_all(&dir).unwrap();
    let all = [
        ("synthetic-gyro-x-lock-steps", gyro_x_lock_steps()),
        ("synthetic-gyro-split-point-jitter", gyro_split_point_jitter()),
        ("synthetic-gyro-gap", with_gap()),
        ("synthetic-gyro-gesture", gyro_gesture()),
        ("synthetic-stick-four-direction-sweep", stick_four_direction_sweep()),
        ("synthetic-stick-rotation-circle", stick_rotation_circle()),
    ];
    for (name, rec) in all {
        rec.validate().unwrap();
        let path = dir.join(format!("{name}.shrec.json"));
        std::fs::write(&path, rec.to_json() + "\n").unwrap();
        println!("wrote {}", path.display());
    }
}
