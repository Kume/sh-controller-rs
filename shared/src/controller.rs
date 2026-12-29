//! 入力（ボタン・スティック・ジャイロ）と設定から、送るキーを決める。
//!
//! - 押すたびに 1 つのキーレポート（修飾キー + キー 1 つ）を送る。離したときは `RELEASED` を送る
//! - 通常ボタンは番号の小さいものが優先。押されているボタンに設定があればスティックは見ない
//!
//! ジェスチャー: ボタンを押してからの回転量を軸ごとに足していき、最初にしきい値を超えた軸と向きに決める
//! （同時に超えたら、最も大きく回した軸）。その向きのキーを押し、ボタンを離すまで押したままにする。
//! 決まったあとは、ボタンを押し直すまで変わらない。決まった向きにキーの設定がなければ何も送らない。
//! sh-config の `SHControllerManager.ts`（Joy-Con テスト画面）と同じ決め方。
//!
//! 組み合わせボタンを押したとき: 押したままの通常ボタンを、新しい組み合わせで解釈し直す。
//!
//! 組み合わせボタンを離したとき: その時点で押されていたボタンと、倒されていたスティック（方向キーの設定）を
//! 「保留」にし、一度離すまで何も送らない。組み合わせボタンを先に離しても、単独側のキーが余分に入力されないように
//! するため（例: Z + R = Ctrl+A、R = a のとき、Z を先に離しても a は入力されない）。
//! 保留は、組み合わせボタンをもう一度押したときにも解ける。
//! スティックの回転は、離した瞬間にはキーが出ない（基準を取り直すだけ）ので保留しない。

use heapless::Deque;

use crate::config::{
    ButtonConfig, Config, GestureButtonConfig, KeyboardValue, MAX_BUTTONS, MAX_STICKS, PositiveAndNegative, RotateButtonConfig, StickConfig,
};
use crate::params::Params;
use crate::rotation::RotationCounter;

/// 送信待ちのキーの最大数。溢れそうなときは新しいキーを捨てる
pub const KEY_QUEUE_SIZE: usize = 32;
pub type KeyQueue = Deque<KeyboardValue, KEY_QUEUE_SIZE>;

/// 入力の読み取り。ボードごとに実装する
pub trait Inputs {
    /// ボタン番号 `index`（設定データのボタン番号）が押されているか
    fn button(&self, index: u8) -> bool;
    /// スティックの倒し量 (x, y)。それぞれ -1.0〜1.0
    fn stick(&self, index: usize) -> (f32, f32);
}

/// ジャイロの測定値 1 回分
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MotionSample {
    /// この測定値が表す期間 [秒]
    pub time_span_s: f32,
    /// 角速度 (x, y, z)。1 回転/秒 = 1.0
    pub gyro: [f32; 3],
}

/// [`Controller::debug_state`] の戻り値
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DebugState {
    /// 押されている組み合わせボタン（bit i = 組み合わせボタン i）
    pub combination: u8,
    /// 有効な通常ボタンの位置 + 1（0 = なし）
    pub button: u8,
    /// 最後に送ったキー
    pub last_key: KeyboardValue,
    /// ジャイロ回転ボタンを押している間の状態
    pub gyro_rotation: Option<RotationDebug>,
    /// ジェスチャーボタンを押している間の状態
    pub gesture: Option<GestureDebug>,
    /// スティック回転の状態
    pub stick_rotation: Option<StickRotationDebug>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RotationDebug {
    /// 軸ごとの積算回転量（分割数を掛けた値）
    pub total: [f32; 3],
    /// 軸ごとの、越えた分割点の数
    pub count: [i32; 3],
    pub locked_axis: Option<u8>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GestureDebug {
    /// ボタンを押してからの軸ごとの回転量 [度]。軸が決まったら、そこで止まる
    pub angle_deg: [f32; 3],
    /// 決まった軸（0 = x、1 = y、2 = z）
    pub axis: Option<u8>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StickRotationDebug {
    pub total: f32,
    pub count: i32,
    /// 上を 0、時計回りを正、1 周を 1.0 とした角度
    pub last_angle: f32,
    pub is_in_center_area: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    None,
    /// ジャイロ回転ボタンを押している間
    RotateMotion { locked_axis: Option<usize>, rotation: [RotationCounter; 3] },
    /// ジェスチャーボタンを押している間。`axis` は決まった軸
    Gesture { angle_deg: [f32; 3], axis: Option<usize> },
    /// スティック回転
    StickRotation { rotation: RotationCounter, last_angle: f32, is_in_center_area: bool },
}

impl State {
    fn stick_rotation(angle: f32, is_in_center_area: bool) -> Self {
        State::StickRotation { rotation: RotationCounter::new(), last_angle: angle, is_in_center_area }
    }
}

pub struct Controller {
    params: Params,
    state: State,
    last_key: KeyboardValue,
    last_combination: u8,
    /// 押されている通常ボタンの位置 + 1（0 = なし）
    last_button: u8,
    /// 前回押されていた通常ボタン（bit i = `Config::standard_buttons()` の i 番目）
    last_pressed: u16,
    /// 前回倒されていたスティック（bit i = スティック i）
    last_tilted: u8,
    /// 保留中の通常ボタン。離すまで無視する（ビットの意味は `last_pressed` と同じ）
    held_buttons: u16,
    /// 保留中のスティック。中央に戻すまで方向キーを送らない
    held_sticks: u8,
}

// 上のビットの並びに全部のボタン・スティックが収まることを、コンパイル時に確かめる
const _: () = assert!(MAX_BUTTONS <= u16::BITS as usize && MAX_STICKS <= u8::BITS as usize);

impl Default for Controller {
    fn default() -> Self {
        Self::new()
    }
}

fn push(keys: &mut KeyQueue, key: KeyboardValue) {
    if keys.len() < KEY_QUEUE_SIZE - 1 {
        let _ = keys.push_back(key);
    }
}

/// キーを押して離す
fn push_tap(keys: &mut KeyQueue, key: KeyboardValue) {
    if keys.len() < KEY_QUEUE_SIZE - 2 {
        let _ = keys.push_back(key);
        let _ = keys.push_back(KeyboardValue::RELEASED);
    }
}

/// カウントの増減の数だけ、正方向・負方向のキーを押して離す
fn push_count_diff(keys: &mut KeyQueue, count_diff: i32, config: &PositiveAndNegative) {
    let (key, times) =
        if count_diff >= 0 { (config.positive, count_diff) } else { (config.negative, -count_diff) };
    if !key.is_released() {
        for _ in 0..times {
            push_tap(keys, key);
        }
    }
}

/// 最も大きく回した軸（1 分割以上回していなければ None）
fn dominant_axis(rotation: &[RotationCounter; 3]) -> Option<usize> {
    let abs = rotation.map(|r| libm::fabsf(r.total()));
    let max = abs[0].max(abs[1]).max(abs[2]);
    if max < 1.0 { None } else { abs.iter().position(|&a| a == max) }
}

/// 最も大きく回した軸（`threshold` 未満なら None）
fn gesture_axis(angle_deg: &[f32; 3], threshold: f32) -> Option<usize> {
    let abs = angle_deg.map(libm::fabsf);
    let max = abs[0].max(abs[1]).max(abs[2]);
    if max < threshold { None } else { abs.iter().position(|&a| a == max) }
}

impl Controller {
    pub const fn new() -> Self {
        Self::with_params(Params::DEFAULT)
    }

    /// パラメータを変えて作る（再生ツールでの検討用。ファームウェアは [`Self::new`] を使う）
    pub const fn with_params(params: Params) -> Self {
        Self {
            params,
            state: State::None,
            last_key: KeyboardValue::RELEASED,
            last_combination: 0,
            last_button: 0,
            last_pressed: 0,
            last_tilted: 0,
            held_buttons: 0,
            held_sticks: 0,
        }
    }

    /// 内部状態の写し。再生ツールが途中経過を記録するために使う（ファームウェアからは呼ばない）
    pub fn debug_state(&self) -> DebugState {
        let mut s = DebugState {
            combination: self.last_combination,
            button: self.last_button,
            last_key: self.last_key,
            ..DebugState::default()
        };
        match self.state {
            State::None => {}
            State::RotateMotion { locked_axis, rotation } => {
                s.gyro_rotation = Some(RotationDebug {
                    total: rotation.map(|r| r.total()),
                    count: rotation.map(|r| r.count()),
                    locked_axis: locked_axis.map(|a| a as u8),
                });
            }
            State::Gesture { angle_deg, axis } => {
                s.gesture = Some(GestureDebug { angle_deg, axis: axis.map(|a| a as u8) });
            }
            State::StickRotation { rotation, last_angle, is_in_center_area } => {
                s.stick_rotation = Some(StickRotationDebug {
                    total: rotation.total(),
                    count: rotation.count(),
                    last_angle,
                    is_in_center_area,
                });
            }
        }
        s
    }

    /// 1 周期分の処理。送るキーを `keys` に積む
    pub fn tick(&mut self, config: &Config, inputs: &impl Inputs, motion: &[MotionSample], keys: &mut KeyQueue) {
        let mut combination = 0u8;
        for (bit, &number) in config.combination_buttons().iter().enumerate() {
            if inputs.button(number) {
                combination |= 1 << bit;
            }
        }
        let Some(combination_config) = config.combination(combination as usize) else {
            return;
        };

        self.update_held(config, inputs, combination);

        // 押されている通常ボタン（保留中のものを除く）のうち、設定のある最初のもの
        let mut button = ButtonConfig::Empty;
        let mut button_number = 0;
        for (index, &number) in config.standard_buttons().iter().enumerate() {
            let held = self.held_buttons & (1 << index) != 0;
            if inputs.button(number) && !held && combination_config.buttons[index] != ButtonConfig::Empty {
                button = combination_config.buttons[index];
                button_number = index as u8 + 1;
                break;
            }
        }

        let changed = combination != self.last_combination || button_number != self.last_button;
        if changed && !self.last_key.is_released() {
            self.last_key = KeyboardValue::RELEASED;
            push(keys, self.last_key);
        }
        self.last_combination = combination;
        self.last_button = button_number;

        match button {
            ButtonConfig::Empty => {}
            ButtonConfig::Standard(key) => {
                if changed {
                    self.last_key = key;
                    push(keys, key);
                }
                return;
            }
            ButtonConfig::Gesture(gesture) => {
                if changed {
                    // 今回の測定値は押す前の動きなので、次の周期から足し始める
                    self.state = State::Gesture { angle_deg: [0.0; 3], axis: None };
                } else {
                    self.process_gesture(&gesture, motion, keys);
                }
                return;
            }
            ButtonConfig::Rotation(rotate) => {
                if changed {
                    self.state = State::RotateMotion { locked_axis: None, rotation: [RotationCounter::new(); 3] };
                }
                self.process_button_rotation(&rotate, motion, keys);
                return;
            }
        }

        let offset = config.keypad().stick_rotate_offset();
        for (index, stick) in combination_config.sticks.iter().take(config.stick_count()).enumerate() {
            if *stick == StickConfig::Empty {
                continue;
            }

            let (x, y) = inputs.stick(index);
            if !self.is_tilted((x, y)) {
                match stick {
                    StickConfig::Rotate { .. } => self.state = State::stick_rotation(0.0, true),
                    _ => {
                        if !self.last_key.is_released() {
                            self.last_key = KeyboardValue::RELEASED;
                            push(keys, self.last_key);
                        }
                    }
                }
                continue;
            }

            if self.held_sticks & (1 << index) != 0 && !matches!(stick, StickConfig::Rotate { .. }) {
                continue;
            }

            // 上を 0、時計回りを正、1 周を 1.0 とした角度
            let angle = libm::fmodf(1.25 - libm::atan2f(y, x) / (2.0 * core::f32::consts::PI) + offset, 1.0);

            match stick {
                StickConfig::FourButton(direction_keys) => {
                    if self.press_direction(direction_keys, angle, keys) {
                        return;
                    }
                }
                StickConfig::EightButton(direction_keys) => {
                    if self.press_direction(direction_keys, angle, keys) {
                        return;
                    }
                }
                StickConfig::Rotate { split_size, key } => {
                    let rotation = match self.state {
                        State::StickRotation { rotation, last_angle, is_in_center_area: false } if !changed => {
                            Some((rotation, last_angle))
                        }
                        _ => None,
                    };
                    let Some((mut rotation, last_angle)) = rotation else {
                        // 回し始め。この位置を基準にする
                        self.state = State::stick_rotation(angle, false);
                        if changed {
                            self.last_key = KeyboardValue::RELEASED;
                        }
                        continue;
                    };

                    let mut diff = angle - last_angle;
                    if diff < -0.5 {
                        diff += 1.0;
                    } else if diff > 0.5 {
                        diff -= 1.0;
                    }
                    let count_diff = rotation.add_with_hysteresis(diff * *split_size as f32, self.params.rotation_hysteresis);
                    self.state = State::StickRotation { rotation, last_angle: angle, is_in_center_area: false };
                    push_count_diff(keys, count_diff, key);
                }
                StickConfig::Empty => {}
            }
        }
    }

    fn is_tilted(&self, (x, y): (f32, f32)) -> bool {
        x * x + y * y > self.params.stick_center_threshold
    }

    /// 保留中のボタンとスティックを更新する（このファイルの先頭の「組み合わせボタンを離したとき」）
    fn update_held(&mut self, config: &Config, inputs: &impl Inputs, combination: u8) {
        let mut pressed = 0u16;
        for (index, &number) in config.standard_buttons().iter().enumerate() {
            if inputs.button(number) {
                pressed |= 1 << index;
            }
        }
        let mut tilted = 0u8;
        for index in 0..config.stick_count() {
            if self.is_tilted(inputs.stick(index)) {
                tilted |= 1 << index;
            }
        }

        // Rust メモ: 整数の `!` は全ビットの反転（C++ / C# の `~`）
        let released = self.last_combination & !combination;
        if released != 0 {
            // 前から押されていたものだけを保留する。同時に新しく押されたボタンは普通に扱う
            self.held_buttons |= self.last_pressed;
            self.held_sticks |= self.last_tilted;
        } else if combination != self.last_combination {
            self.held_buttons = 0;
            self.held_sticks = 0;
        }
        // 離したものは保留を解く
        self.held_buttons &= pressed;
        self.held_sticks &= tilted;

        self.last_pressed = pressed;
        self.last_tilted = tilted;
    }

    /// 角度に対応する方向のキーを押す。押したら true
    fn press_direction<const N: usize>(&mut self, keys_for_direction: &[KeyboardValue; N], angle: f32, keys: &mut KeyQueue) -> bool {
        let index = (libm::roundf(angle * N as f32) as usize) % N;
        let key = keys_for_direction[index];
        if !key.is_released() && key != self.last_key {
            push(keys, key);
            self.last_key = key;
            true
        } else {
            false
        }
    }

    fn process_gesture(&mut self, config: &GestureButtonConfig, motion: &[MotionSample], keys: &mut KeyQueue) {
        // Rust メモ: `let … else` は、パターンに合わなければ else 側（ここでは return）に進む。
        // `axis @ None` は「None のときだけ合い、その場所を axis という名前で書き換えられるようにする」
        let State::Gesture { angle_deg, axis: axis @ None } = &mut self.state else {
            return;
        };

        for sample in motion {
            for (angle, gyro) in angle_deg.iter_mut().zip(sample.gyro) {
                *angle += gyro * self.params.gyro_dps_per_unit * sample.time_span_s;
            }
        }
        let Some(decided) = gesture_axis(angle_deg, self.params.gesture_threshold_deg) else {
            return;
        };
        *axis = Some(decided);

        let rotate = &config.rotate[decided];
        let key = if angle_deg[decided] < 0.0 { rotate.negative } else { rotate.positive };
        if !key.is_released() {
            self.last_key = key;
            push(keys, key);
        }
    }

    fn process_button_rotation(&mut self, config: &RotateButtonConfig, motion: &[MotionSample], keys: &mut KeyQueue) {
        let State::RotateMotion { locked_axis, rotation } = &mut self.state else {
            return;
        };

        let hysteresis = self.params.rotation_hysteresis;
        let active = |axis: usize| locked_axis.is_none_or(|locked| locked == axis);
        let mut adding = [0.0f32; 3];
        for sample in motion {
            for axis in 0..3 {
                if active(axis) {
                    adding[axis] += sample.gyro[axis] * config.split_size[axis] as f32 * sample.time_span_s;
                }
            }
        }
        let mut diff = [0i32; 3];
        for axis in 0..3 {
            if active(axis) {
                diff[axis] = rotation[axis].add_with_hysteresis(adding[axis], hysteresis);
            }
        }

        if locked_axis.is_none() && config.locks_axis {
            *locked_axis = dominant_axis(rotation);
            if let Some(locked) = *locked_axis {
                for axis in (0..3).filter(|&a| a != locked) {
                    rotation[axis].reset();
                    diff[axis] = 0;
                }
            }
        }

        for axis in 0..3 {
            push_count_diff(keys, diff[axis], &config.rotate[axis]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::KeypadId;

    const ALL: &[KeypadId] = &[KeypadId::ShControllerNrf52XiaoL, KeypadId::ShControllerNrf52XiaoSenseR];

    /// config.rs のテストと同じもの（sh-config の encodeSHConfig で生成）
    const SIMPLE: &[u8] = &[
        1, 0, 4, 0, 255, 255, 255, 3, 17, 29, 32, 1, 4, 48, 161, 5, 2, 16, 64, 82, 79, 81, 80,
    ];
    const COMBO: &[u8] = &[
        1, 0, 5, 0, 0, 1, 255, 3, 19, 8, 0, 32, 0, 45, 46, 1, 29, 0, 96, 65, 32, 47, 48, 1, 64, 82, 0, 4, 0, 64, 0, 5,
        0, 1, 6, 2, 3, 0, 1, 32, 128, 1, 2, 3, 4, 5, 6, 7, 8, 0,
    ];

    #[derive(Default)]
    struct TestInputs {
        buttons: u32,
        stick: (f32, f32),
    }

    impl Inputs for TestInputs {
        fn button(&self, index: u8) -> bool {
            self.buttons & (1 << index) != 0
        }
        fn stick(&self, _index: usize) -> (f32, f32) {
            self.stick
        }
    }

    fn kv(modifier: u8, key_code: u8) -> KeyboardValue {
        KeyboardValue::new(modifier, key_code)
    }

    const R: KeyboardValue = KeyboardValue::RELEASED;

    struct Harness {
        config: Config,
        controller: Controller,
        inputs: TestInputs,
    }

    impl Harness {
        fn new(data: &[u8]) -> Self {
            Self { config: Config::parse(data, ALL).unwrap(), controller: Controller::new(), inputs: TestInputs::default() }
        }

        fn tick_with(&mut self, motion: &[MotionSample]) -> Vec<KeyboardValue> {
            let mut keys = KeyQueue::new();
            self.controller.tick(&self.config, &self.inputs, motion, &mut keys);
            keys.into_iter().collect()
        }

        fn tick(&mut self) -> Vec<KeyboardValue> {
            self.tick_with(&[])
        }

        /// 上を 0、時計回りを正とした角度（1 周 = 1.0）の向きにスティックを倒す。機種の補正を打ち消して与える
        fn stick_to(&mut self, angle: f32) {
            let raw = angle - self.config.keypad().stick_rotate_offset();
            let rad = (0.25 - raw) * 2.0 * core::f32::consts::PI;
            self.inputs.stick = (libm::cosf(rad), libm::sinf(rad));
        }
    }

    #[test]
    fn standard_button_press_and_release() {
        let mut h = Harness::new(SIMPLE);
        assert_eq!(h.tick(), []);
        h.inputs.buttons = 1 << 0; // R = Ctrl+Z
        assert_eq!(h.tick(), [kv(0x01, 0x1d)]);
        assert_eq!(h.tick(), [], "押しっぱなしでは繰り返さない");
        h.inputs.buttons = 0;
        assert_eq!(h.tick(), [R]);
        assert_eq!(h.tick(), []);
    }

    #[test]
    fn lower_numbered_button_wins() {
        let mut h = Harness::new(SIMPLE);
        h.inputs.buttons = (1 << 4) | (1 << 9);
        assert_eq!(h.tick(), [kv(0, 0x04)]);
        // 優先側を離すと、押し続けている方に切り替わる
        h.inputs.buttons = 1 << 9;
        assert_eq!(h.tick(), [R, kv(0x0a, 0x05)]);
    }

    #[test]
    fn button_without_config_falls_through_to_stick() {
        let mut h = Harness::new(SIMPLE);
        h.inputs.buttons = 1 << 1; // L は未設定
        h.stick_to(0.0);
        assert_eq!(h.tick(), [kv(0, 0x52)]);
    }

    #[test]
    fn four_button_stick() {
        let mut h = Harness::new(SIMPLE);
        h.stick_to(0.0);
        assert_eq!(h.tick(), [kv(0, 0x52)], "上");
        assert_eq!(h.tick(), []);
        h.stick_to(0.25);
        assert_eq!(h.tick(), [kv(0x01, 0x4f)], "右");
        h.stick_to(0.5);
        assert_eq!(h.tick(), [kv(0, 0x51)], "下");
        h.stick_to(0.75);
        assert_eq!(h.tick(), [kv(0x04, 0x50)], "左");
        h.inputs.stick = (0.1, 0.1);
        assert_eq!(h.tick(), [R], "中央に戻すと離す");
    }

    #[test]
    fn combination_switches_config() {
        let mut h = Harness::new(COMBO);
        // R（ボタン 0）を押しながら 4（ボタン 9）
        h.inputs.buttons = (1 << 0) | (1 << 9);
        assert_eq!(h.tick(), [kv(0, 0x06)]);
        // L（ボタン 1）を押しながらスティックを右下へ → 8 方向の 4 番目
        h.inputs.buttons = 1 << 1;
        h.stick_to(0.375);
        assert_eq!(h.tick(), [R, kv(0, 4)]);
        h.stick_to(0.625);
        assert_eq!(h.tick(), [kv(0x02, 6)]);
    }

    /// 左手用。組み合わせボタン Z（ボタン 2）
    /// - なし: R = a, L = b, スティック = 4 方向（1, 2, 3, 4）
    /// - Z: R = Ctrl+a, スティック = 4 方向（5, 6, 7, 8）
    const HOLD: &[u8] = &[
        1, 0, 4, 0, 2, 255, 255, //
        3, 0x01, 0x04, 0x01, 0x05, 0x60, 0x02, 0, 0, 0x1e, 0x1f, 0x20, 0x21, //
        3, 0x11, 0x04, 0x70, 0x02, 0, 0, 0x22, 0x23, 0x24, 0x25,
    ];
    const BTN_R: u32 = 1 << 0;
    const BTN_L: u32 = 1 << 1;
    const BTN_Z: u32 = 1 << 2;

    #[test]
    fn releasing_combination_first_does_not_send_the_single_key() {
        let mut h = Harness::new(HOLD);
        h.inputs.buttons = BTN_Z;
        assert_eq!(h.tick(), []);
        h.inputs.buttons = BTN_Z | BTN_R;
        assert_eq!(h.tick(), [kv(0x01, 0x04)]);
        h.inputs.buttons = BTN_R;
        assert_eq!(h.tick(), [R], "Z を先に離しても a は出ない");
        assert_eq!(h.tick(), []);
        // 保留中でも、ほかのボタンは使える
        h.inputs.buttons = BTN_R | BTN_L;
        assert_eq!(h.tick(), [kv(0, 0x05)]);
        h.inputs.buttons = BTN_R;
        assert_eq!(h.tick(), [R]);
        h.inputs.buttons = 0;
        assert_eq!(h.tick(), []);
        // 一度離せば元どおり
        h.inputs.buttons = BTN_R;
        assert_eq!(h.tick(), [kv(0, 0x04)]);
    }

    #[test]
    fn unassigned_button_is_also_held_after_combination_release() {
        let mut h = Harness::new(HOLD);
        h.inputs.buttons = BTN_Z | BTN_L; // Z + L は未設定
        assert_eq!(h.tick(), []);
        h.inputs.buttons = BTN_L;
        assert_eq!(h.tick(), []);
    }

    #[test]
    fn pressing_combination_reinterprets_held_button() {
        let mut h = Harness::new(HOLD);
        h.inputs.buttons = BTN_R;
        assert_eq!(h.tick(), [kv(0, 0x04)]);
        h.inputs.buttons = BTN_R | BTN_Z;
        assert_eq!(h.tick(), [R, kv(0x01, 0x04)], "押したときは新しい組み合わせで解釈し直す");
        h.inputs.buttons = BTN_R;
        assert_eq!(h.tick(), [R]);
        h.inputs.buttons = BTN_R | BTN_Z;
        assert_eq!(h.tick(), [kv(0x01, 0x04)], "押し直すと保留が解ける");
    }

    #[test]
    fn button_pressed_at_the_moment_of_combination_release_works() {
        let mut h = Harness::new(HOLD);
        h.inputs.buttons = BTN_Z;
        h.tick();
        h.inputs.buttons = BTN_R;
        assert_eq!(h.tick(), [kv(0, 0x04)]);
    }

    #[test]
    fn direction_stick_is_held_after_combination_release() {
        let mut h = Harness::new(HOLD);
        h.inputs.buttons = BTN_Z;
        h.stick_to(0.0);
        assert_eq!(h.tick(), [kv(0, 0x22)]);
        h.inputs.buttons = 0;
        assert_eq!(h.tick(), [R]);
        h.stick_to(0.25);
        assert_eq!(h.tick(), [], "中央に戻すまで、別の方向に倒しても出ない");
        h.inputs.stick = (0.0, 0.0);
        assert_eq!(h.tick(), []);
        h.stick_to(0.25);
        assert_eq!(h.tick(), [kv(0, 0x1f)]);
    }

    /// スティックの値が小さい個体用のパラメータは、方向キーと回転の両方に効く
    #[test]
    fn tilt50_accepts_shallow_tilt() {
        const TILT: f32 = 0.6; // 50% と約 77% の間
        for (params, works) in [(Params::DEFAULT, false), (Params::TILT50, true)] {
            let shallow = |h: &mut Harness, angle: f32| {
                h.stick_to(angle);
                h.inputs.stick = (h.inputs.stick.0 * TILT, h.inputs.stick.1 * TILT);
                h.tick()
            };
            let mut h = Harness::new(HOLD);
            h.controller = Controller::with_params(params);
            assert_eq!(shallow(&mut h, 0.0), if works { vec![kv(0, 0x1e)] } else { vec![] });

            let mut h = Harness::new(COMBO); // 回転 16 分割
            h.controller = Controller::with_params(params);
            assert_eq!(shallow(&mut h, 0.0), []);
            assert_eq!(shallow(&mut h, 0.0625 * 1.5), if works { vec![kv(0, 0x2f), R] } else { vec![] });
        }
    }

    #[test]
    fn rotate_stick() {
        let mut h = Harness::new(COMBO); // 組み合わせなし: 回転 16 分割、+ = 0x2f, - = Shift+0x30
        h.stick_to(0.0);
        assert_eq!(h.tick(), [], "回し始めは基準を取るだけ");
        h.stick_to(0.0625 * 2.5); // 2.5 分割分、時計回り
        assert_eq!(h.tick(), [kv(0, 0x2f), R, kv(0, 0x2f), R]);
        // 向きが変わった直後は分割点を 1.25 越えるまで変わらない（2.5 → 1.0 は越えたのが 1.0 分だけ）
        h.stick_to(0.0625 * 1.0);
        assert_eq!(h.tick(), []);
        h.stick_to(0.0625 * 0.5); // 2.5 → 0.5: 分割点 2 → 0
        assert_eq!(h.tick(), [kv(0x02, 0x30), R, kv(0x02, 0x30), R]);
        h.inputs.stick = (0.0, 0.0);
        assert_eq!(h.tick(), []);
        // 中央を経由したら基準を取り直す
        h.stick_to(0.5);
        assert_eq!(h.tick(), []);
    }

    #[test]
    fn rotate_stick_wraps_around_top() {
        let mut h = Harness::new(COMBO);
        h.stick_to(0.95);
        h.tick();
        h.stick_to(0.05 + 0.0625); // 上をまたいで 0.1625 = 2.6 分割分
        assert_eq!(h.tick(), [kv(0, 0x2f), R, kv(0, 0x2f), R]);
    }

    #[test]
    fn rotation_button_with_axis_lock() {
        let mut h = Harness::new(COMBO); // Z（ボタン 2）: 軸ロック、x 8 分割、z 32 分割
        h.inputs.buttons = 1 << 2;
        let sample = |x: f32, z: f32| MotionSample { time_span_s: 0.1, gyro: [x, 0.0, z] };
        // x を 1 回転/秒で 0.1 秒 → 0.8 分割、z は 0.1 回転/秒 → 0.32 分割。まだどちらも 1 未満
        assert_eq!(h.tick_with(&[sample(1.0, 0.1)]), []);
        // x が 1.6 分割に達し、x でロック。z の積算は捨てる
        assert_eq!(h.tick_with(&[sample(1.0, 0.1)]), [kv(0, 0x2d), R]);
        // ロック後は z を回しても何も出ない
        assert_eq!(h.tick_with(&[sample(0.0, 5.0)]), []);
        // 1.6 → -0.8 分割: 分割点 1 → -1
        assert_eq!(h.tick_with(&[sample(-3.0, 0.0)]), [kv(0, 0x2e), R, kv(0, 0x2e), R]);
        // 離してから押し直すとロック解除
        h.inputs.buttons = 0;
        h.tick();
        h.inputs.buttons = 1 << 2;
        assert_eq!(h.tick_with(&[sample(0.0, 0.5)]), [kv(0x01, 0x1d), R]);
    }

    /// COMBO の R + 上3 = ジェスチャー。x 正 = A、z 負 = Alt+B、ほかの向きは設定なし
    const BTN_GESTURE: u32 = (1 << 0) | (1 << 7);

    /// 1 周期で x, y, z 軸をこの角度 [度] だけ回す
    fn turn(deg: [f32; 3]) -> [MotionSample; 1] {
        [MotionSample { time_span_s: 1.0 / 60.0, gyro: deg.map(|d| d * 60.0 / 300.0) }]
    }

    /// ジェスチャーボタンを押したところまで進める
    fn gesture_pressed() -> Harness {
        let mut h = Harness::new(COMBO);
        h.inputs.buttons = BTN_GESTURE;
        assert_eq!(h.tick(), []);
        h
    }

    #[test]
    fn gesture_presses_key_until_button_is_released() {
        let mut h = gesture_pressed();
        assert_eq!(h.tick_with(&turn([10.0, 0.0, 0.0])), []);
        assert_eq!(h.tick_with(&turn([7.0, 0.0, 0.0])), [], "17 度ではまだ決まらない");
        assert_eq!(h.tick_with(&turn([2.0, 0.0, 0.0])), [kv(0, 0x04)]);
        assert_eq!(h.tick_with(&turn([30.0, 0.0, 0.0])), [], "1 回だけ送る");
        assert_eq!(h.tick_with(&turn([0.0, 0.0, -90.0])), [], "決まったあとは、ほかの軸に変わらない");
        h.inputs.buttons = 0;
        assert_eq!(h.tick(), [R]);
        assert_eq!(h.tick(), []);
    }

    #[test]
    fn gesture_negative_direction_and_largest_axis() {
        let mut h = gesture_pressed();
        assert_eq!(h.tick_with(&turn([19.0, 0.0, -25.0])), [kv(0x04, 0x05)]);
    }

    #[test]
    fn gesture_is_measured_from_the_button_press() {
        let mut h = Harness::new(COMBO);
        h.inputs.buttons = BTN_GESTURE;
        assert_eq!(h.tick_with(&turn([90.0, 0.0, 0.0])), [], "押した瞬間の測定値は使わない");
        assert_eq!(h.tick_with(&turn([17.0, 0.0, 0.0])), []);
        // 戻した分は差し引く
        assert_eq!(h.tick_with(&turn([-10.0, 0.0, 0.0])), []);
        assert_eq!(h.tick_with(&turn([10.0, 0.0, 0.0])), []);
        assert_eq!(h.tick_with(&turn([2.0, 0.0, 0.0])), [kv(0, 0x04)]);
    }

    #[test]
    fn gesture_without_key_sends_nothing_until_pressed_again() {
        let mut h = gesture_pressed();
        assert_eq!(h.tick_with(&turn([0.0, 30.0, 0.0])), [], "y 軸は設定なし");
        assert_eq!(h.tick_with(&turn([60.0, 0.0, 0.0])), [], "もう決まっているので x にはならない");
        h.inputs.buttons = 1 << 0;
        assert_eq!(h.tick(), []);
        h.inputs.buttons = BTN_GESTURE;
        assert_eq!(h.tick(), []);
        assert_eq!(h.tick_with(&turn([20.0, 0.0, 0.0])), [kv(0, 0x04)], "押し直すと、また最初から");
    }

    #[test]
    fn gesture_without_gyro_sends_nothing() {
        let mut h = gesture_pressed();
        for _ in 0..100 {
            assert_eq!(h.tick(), []);
        }
        h.inputs.buttons = 0;
        assert_eq!(h.tick(), []);
    }

    #[test]
    fn queue_overflow_drops_new_keys() {
        let mut h = Harness::new(COMBO);
        h.inputs.buttons = 1 << 2;
        // 1 回で 100 分割分回す。キューの上限を超えた分は捨てる
        let keys = h.tick_with(&[MotionSample { time_span_s: 1.0, gyro: [12.5, 0.0, 0.0] }]);
        assert_eq!(keys.len(), KEY_QUEUE_SIZE - 2);
    }
}
