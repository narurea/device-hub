//! 簡易水冷のポンプ/ファンの出力表: 水温 20–59°C の 1°C ごとの出力 %。
//!
//! 表は本体が持って自分で動くので、アプリが止まっていても効き続ける。だから**どの設定でも**
//! 守る下限をここで決める: ポンプは止まる・弱すぎる値にしない、水温が上がったら必ず 100%。

use crate::model::{DeviceState, SettingValue};
use std::collections::BTreeMap;

/// 表の先頭と末尾の水温 (°C)。
pub const T_MIN: usize = 20;
pub const T_MAX: usize = 59;
pub const POINTS: usize = T_MAX - T_MIN + 1;
pub type Table = [u8; POINTS];

/// 固定値で選べる下限 (%)。
pub const PUMP_MIN: u8 = 50;
pub const FAN_MIN: u8 = 25;

/// この水温から出力の下限を上げ始め、`GUARD_FULL` で 100% にする。
pub const GUARD_FROM: usize = 45;
pub const GUARD_FULL: usize = 55;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Pump,
    Fan,
}

/// `pump_mode` / `fan_mode` の値。
pub mod mode {
    /// アプリからは送らない (既定)。
    pub const KEEP: i64 = 0;
    pub const QUIET: i64 = 1;
    pub const STANDARD: i64 = 2;
    pub const PERFORMANCE: i64 = 3;
    pub const FIXED: i64 = 4;
}

impl Part {
    pub const ALL: [Part; 2] = [Part::Pump, Part::Fan];

    pub fn name(self) -> &'static str {
        match self {
            Part::Pump => "ポンプ",
            Part::Fan => "ファン",
        }
    }
    pub fn mode_id(self) -> &'static str {
        match self {
            Part::Pump => "pump_mode",
            Part::Fan => "fan_mode",
        }
    }
    pub fn fixed_id(self) -> &'static str {
        match self {
            Part::Pump => "pump_fixed",
            Part::Fan => "fan_fixed",
        }
    }
    pub fn min(self) -> u8 {
        match self {
            Part::Pump => PUMP_MIN,
            Part::Fan => FAN_MIN,
        }
    }

    /// 送る表。`KEEP` と知らない値は None (送らない)。
    pub fn table(self, mode: i64, fixed: u8) -> Option<Table> {
        let flat = [(T_MIN, fixed)];
        // (水温, 出力 %)。間は直線、端の外は端の値。
        let curve: &[(usize, u8)] = match (self, mode) {
            (_, mode::FIXED) => &flat,
            (Part::Pump, mode::QUIET) => &[(35, 60), (45, 80), (55, 100)],
            (Part::Pump, mode::STANDARD) => &[(30, 70), (45, 90), (52, 100)],
            (Part::Pump, mode::PERFORMANCE) => &[(25, 85), (40, 100)],
            (Part::Fan, mode::QUIET) => &[(32, 30), (40, 50), (55, 100)],
            (Part::Fan, mode::STANDARD) => &[(28, 35), (38, 60), (50, 100)],
            (Part::Fan, mode::PERFORMANCE) => &[(25, 50), (35, 75), (45, 100)],
            _ => return None,
        };
        Some(std::array::from_fn(|i| {
            let t = T_MIN + i;
            at(curve, t).max(self.min()).max(guard(t)).min(100)
        }))
    }
}

/// 折れ線の `t` での値。
fn at(curve: &[(usize, u8)], t: usize) -> u8 {
    let Some(hi) = curve.iter().position(|p| p.0 >= t) else {
        return curve.last().map_or(100, |p| p.1);
    };
    let (t1, d1) = curve[hi];
    if hi == 0 || t1 == t {
        return d1;
    }
    let (t0, d0) = curve[hi - 1];
    let k = (t - t0) as f32 / (t1 - t0) as f32;
    (d0 as f32 + (d1 as f32 - d0 as f32) * k).round() as u8
}

/// 熱いときの下限。`GUARD_FROM` で 50%、`GUARD_FULL` 以上で 100%。
fn guard(t: usize) -> u8 {
    match t {
        t if t < GUARD_FROM => 0,
        t if t >= GUARD_FULL => 100,
        t => (50 + 50 * (t - GUARD_FROM) / (GUARD_FULL - GUARD_FROM)) as u8,
    }
}

/// 利用者が選んだ設定。本体からは読み戻せないので、ドライバが覚えておく。
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub mode: i64,
    pub fixed: u8,
}

impl Choice {
    pub fn initial(part: Part) -> Self {
        let fixed = match part {
            Part::Pump => 70,
            Part::Fan => 50,
        };
        Self {
            mode: mode::KEEP,
            fixed,
        }
    }

    /// 範囲外の値は安全な側へ寄せて受け取る。知らない設定 id は None。
    pub fn with(&self, part: Part, id: &str, v: &SettingValue) -> Option<Self> {
        let mut c = self.clone();
        if id == part.mode_id() {
            c.mode = match v.as_choice() {
                m @ mode::KEEP..=mode::FIXED => m,
                _ => mode::KEEP,
            };
        } else if id == part.fixed_id() {
            c.fixed = v.as_num().round().clamp(part.min() as f32, 100.) as u8;
        } else {
            return None;
        }
        Some(c)
    }

    pub fn from_settings(part: Part, s: &BTreeMap<String, SettingValue>) -> Self {
        [part.mode_id(), part.fixed_id()]
            .into_iter()
            .filter_map(|id| Some((id, s.get(id)?)))
            .fold(Self::initial(part), |c, (id, v)| {
                c.with(part, id, v).unwrap_or(c)
            })
    }

    pub fn settings(&self, part: Part) -> [(String, SettingValue); 2] {
        [
            (part.mode_id().into(), SettingValue::Choice(self.mode)),
            (part.fixed_id().into(), SettingValue::Num(self.fixed as f32)),
        ]
    }

    pub fn table(&self, part: Part) -> Option<Table> {
        part.table(self.mode, self.fixed)
    }
}

/// 表から、その水温での出力 %。
pub fn duty_at(table: &Table, temp: f32) -> u8 {
    table[(temp.max(0.) as usize).clamp(T_MIN, T_MAX) - T_MIN]
}

/// デモ用: 今の設定での出力 %。「そのまま」は None。
pub fn duty(st: &DeviceState, part: Part, temp: f32) -> Option<u8> {
    let table = Choice::from_settings(part, &st.settings).table(part)?;
    Some(duty_at(&table, temp))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// どの設定・どの固定値でも、下限を割らず、水温とともに下がらず、熱ければ 100%。
    #[test]
    fn every_table_is_safe() {
        for part in Part::ALL {
            for m in mode::QUIET..=mode::FIXED {
                for fixed in 0..=u8::MAX {
                    let t = part.table(m, fixed).unwrap();
                    assert!(t.iter().all(|d| (part.min()..=100).contains(d)), "{t:?}");
                    assert!(t.windows(2).all(|w| w[0] <= w[1]), "{part:?} {m}: {t:?}");
                    assert!(t[GUARD_FULL - T_MIN..].iter().all(|d| *d == 100), "{t:?}");
                }
            }
            assert_eq!(part.table(mode::KEEP, 70), None);
            assert_eq!(part.table(99, 70), None);
        }
    }

    #[test]
    fn stronger_modes_never_run_slower() {
        for part in Part::ALL {
            let t =
                [mode::QUIET, mode::STANDARD, mode::PERFORMANCE].map(|m| part.table(m, 0).unwrap());
            for i in 0..POINTS {
                assert!(t[0][i] <= t[1][i] && t[1][i] <= t[2][i], "{part:?} {i}");
            }
        }
    }

    #[test]
    fn fixed_holds_until_hot() {
        let t = Part::Pump.table(mode::FIXED, 60).unwrap();
        assert_eq!(duty_at(&t, 10.), 60);
        assert_eq!(duty_at(&t, 44.9), 60);
        assert_eq!(duty_at(&t, 50.), 75);
        assert_eq!(duty_at(&t, 80.), 100);
    }

    #[test]
    fn bad_values_fall_back_to_safe_ones() {
        let c = Choice::initial(Part::Pump);
        let low = c.with(Part::Pump, "pump_fixed", &SettingValue::Num(0.));
        assert_eq!(low.unwrap().fixed, PUMP_MIN);
        let odd = c.with(Part::Pump, "pump_mode", &SettingValue::Choice(42));
        assert_eq!(odd.unwrap().mode, mode::KEEP);
        assert_eq!(
            c.with(Part::Pump, "fan_mode", &SettingValue::Choice(1)),
            None
        );
    }
}
