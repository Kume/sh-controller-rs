//! 回転量を「分割点をいくつ越えたか」のカウントに変換する。
//!
//! スティックの回転・ジャイロの回転の両方で使う。C++ 版 `ProcessRotationState` と
//! sh-config の `processRotate.ts` からの移植で、テストケースも processRotate.test.ts から持ってきている。
//!
//! 分割点の近くで行ったり来たりしてもキーが連打されないよう、向きが変わった直後は
//! 分割点を 0.25 余分に越えるまでカウントを変えない（ヒステリシス）。

/// 負の方向に回り始めたときに足すオフセット。整数ちょうどを負側の区間に入れるため 1 よりわずかに小さくする。
///
/// 計算は f64 で行う（sh-config の TypeScript 版と同じ精度）。C++ 版は f32 で `0.99999999` と書いていたが、
/// f32 では 1.0 に丸められてしまい、整数ちょうどの扱いが TypeScript 版と食い違っていた
const NEGATIVE_OFFSET: f64 = 0.9999999999;

/// 向きが変わった直後に、分割点を余分に越えなければならない量の既定値（[`crate::params::Params`] で変えられる）
pub const DEFAULT_HYSTERESIS: f32 = 0.25;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RotationCounter {
    last_direction: i8,
    first_direction: i8,
    last_rotate: f64,
    count: i32,
}

impl RotationCounter {
    pub const fn new() -> Self {
        Self { last_direction: 0, first_direction: 0, last_rotate: 0.0, count: 0 }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// 前回からの回転量（分割数を掛けた値。1.0 で分割点 1 つ分）を加え、カウントの増減を返す
    pub fn add(&mut self, rotate: f32) -> i32 {
        self.add_with_hysteresis(rotate, DEFAULT_HYSTERESIS)
    }

    /// [`Self::add`] のヒステリシス幅を指定できる版（再生ツールでの検討用）
    pub fn add_with_hysteresis(&mut self, rotate: f32, hysteresis: f32) -> i32 {
        // 既定の 0.25 なら 1.25 ちょうどになり、以前の定数と同じ計算になる
        let limit = 1.0 + hysteresis as f64;
        let current = self.last_rotate + rotate as f64;
        let offset = if (self.first_direction == 0 && current < 0.0) || self.first_direction == -1 {
            NEGATIVE_OFFSET
        } else {
            0.0
        };

        let diff_from_split_point = current + offset - self.count as f64;
        let mut count = libm::floor(current + offset) as i32;
        if (self.last_direction == -1 && diff_from_split_point > 0.0 && diff_from_split_point < limit)
            || (self.last_direction == 1 && diff_from_split_point < 0.0 && diff_from_split_point > -limit)
        {
            count = self.count;
        }

        let count_diff = count - self.count;
        let direction = count_diff.signum() as i8;
        self.last_rotate = current;
        if self.first_direction == 0 {
            self.first_direction = direction;
        }
        self.last_direction = direction;
        self.count = count;
        count_diff
    }

    /// これまでの回転量の合計
    pub fn total(&self) -> f32 {
        self.last_rotate as f32
    }

    pub fn count(&self) -> i32 {
        self.count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(steps: &[f32]) -> Vec<i32> {
        let mut c = RotationCounter::new();
        steps
            .iter()
            .map(|&s| {
                c.add(s);
                c.count()
            })
            .collect()
    }

    #[test]
    fn forward() {
        assert_eq!(counts(&[0.5, 0.5, 2.0]), [0, 1, 3]);
    }

    #[test]
    fn backward() {
        assert_eq!(counts(&[-0.5, -0.5, -2.0]), [0, -1, -3]);
    }

    #[test]
    fn forward_then_backward() {
        // 反転してわずかに境界を越えた時点では変わらず、0.25 を越えたら変わる
        assert_eq!(counts(&[1.1, -0.2, -0.2, -0.7, -0.1]), [1, 1, 0, 0, -1]);
    }

    #[test]
    fn backward_then_forward() {
        assert_eq!(counts(&[-1.1, 0.2, 0.2, 0.7, 0.1]), [-1, -1, 0, 0, 1]);
    }

    #[test]
    fn returns_count_diff() {
        let mut c = RotationCounter::new();
        assert_eq!(c.add(2.5), 2);
        assert_eq!(c.add(-0.1), 0);
        c.reset();
        assert_eq!(c.count(), 0);
    }
}
