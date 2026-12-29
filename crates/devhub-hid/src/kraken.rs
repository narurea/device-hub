//! NZXT Kraken (液晶つき簡易水冷) — 水温・ポンプ・ファンの読み取りと出力の設定、液晶 (`kraken_lcd.rs`)。
//!
//! report ID つきの 64B HID レポート。`[74 01]` を送ると `[75 01 …]` が 1 件返る
//! (docs/PROTOCOL_NOTES.md §8)。ポンプ/ファンの出力は、利用者が選んだときだけ `cooling` の
//! 安全な表を送る。照明を変える命令は送らない。

use crate::kraken_lcd as lcd;
use crate::saved;
use crate::transport::Channel;
use devhub_core::backend::*;
use devhub_core::cooling::{self, Choice, Part};
use devhub_core::model::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const REPORT_LEN: usize = 64;
/// 1 回の問い合わせで応答を待つ上限。
const REPLY_WAIT: Duration = Duration::from_millis(400);

const STATUS_REQ: u8 = 0x74;
const FW_REQ: u8 = 0x10;
const SPEED_REQ: u8 = 0x72;
/// 出力を変えてから、本体の報告が追いつくのを待つ上限。
const SETTLE: Duration = Duration::from_secs(5);

pub struct KrakenDriver {
    ch: Channel,
    info: DeviceInfo,
    /// 最後に画像を送り終えた時刻 (続けて送らないため)。
    last_upload: Mutex<Option<Instant>>,
    /// 本体のメモリに残っている画像の控え。
    stored: Mutex<Vec<lcd::Stored>>,
    cool: Mutex<Cool>,
}

/// ポンプ/ファンの設定。本体から読み戻せず、電源ユニットを切ると本体側は消えるので、
/// 控えを取っておき、開いたときに 1 回だけ送り直す。
struct Cool {
    pump: Choice,
    fan: Choice,
    /// 控えの置き場所と、その中のこの機器の名前。
    file: Option<PathBuf>,
    key: String,
    /// このハンドルで出力の表を送ったか。
    started: bool,
    /// 開いた直後の送り直しが済んだか。
    restored: bool,
}

impl Cool {
    fn load(file: Option<PathBuf>, key: String) -> Self {
        let v = file
            .as_ref()
            .map_or(serde_json::Value::Null, |f| saved::load(f, &key));
        let choice = |part: Part| {
            let mut s = BTreeMap::new();
            if let Some(m) = v[part.mode_id()].as_i64() {
                s.insert(part.mode_id().into(), SettingValue::Choice(m));
            }
            if let Some(d) = v[part.fixed_id()].as_f64() {
                s.insert(part.fixed_id().into(), SettingValue::Num(d as f32));
            }
            Choice::from_settings(part, &s)
        };
        Self {
            pump: choice(Part::Pump),
            fan: choice(Part::Fan),
            file,
            key,
            started: false,
            restored: false,
        }
    }

    fn get(&mut self, part: Part) -> &mut Choice {
        match part {
            Part::Pump => &mut self.pump,
            Part::Fan => &mut self.fan,
        }
    }

    fn save(&self) -> HubResult<()> {
        let v = serde_json::json!({
            "pump_mode": self.pump.mode,
            "pump_fixed": self.pump.fixed,
            "fan_mode": self.fan.mode,
            "fan_fixed": self.fan.fixed,
        });
        self.file
            .as_ref()
            .ok_or_else(|| "保存先がありません".to_string())
            .and_then(|f| saved::save(f, &self.key, v).map_err(|e| e.to_string()))
            .map_err(|e| {
                HubError::Protocol(format!(
                    "設定は変わりましたが、控えを保存できません。電源を切ると元に戻ります ({e})"
                ))
            })
    }

    /// 出力の表を送る。本体は返事をしない。
    fn send(&mut self, ch: &Channel, part: Part, table: &cooling::Table) -> HubResult<()> {
        if !self.started {
            // 電源投入の直後は、初期化するまで出力の設定が効かないことがある。
            start(ch)?;
            self.started = true;
        }
        // ポンプ 01 01 00 / ファン 02 01 01。
        let mut body = match part {
            Part::Pump => vec![1, 1, 0],
            Part::Fan => vec![2, 1, 1],
        };
        body.extend_from_slice(table);
        ch.send_report(SPEED_REQ, &body).map_err(lost)
    }

    /// 開いたあと最初の 1 回だけ、選んである設定を送り直す。
    fn restore(&mut self, ch: &Channel) -> HubResult<()> {
        if !self.restored {
            for part in Part::ALL {
                if let Some(t) = self.get(part).table(part) {
                    self.send(ch, part, &t)?;
                }
            }
            self.restored = true;
        }
        Ok(())
    }

    /// 設定 1 件。出力が変わるものは送って、本体の報告で確かめてから控える。
    fn apply(
        &mut self,
        ch: &Channel,
        part: Part,
        id: &str,
        value: &SettingValue,
        wait: Duration,
    ) -> HubResult<()> {
        let old = self.get(part).clone();
        let new = old
            .with(part, id, value)
            .ok_or(HubError::Unsupported("設定の変更"))?;
        match new.table(part) {
            Some(t) if Some(t) != old.table(part) || !self.started => {
                self.send(ch, part, &t)?;
                confirm(ch, part, &t, wait)?;
            }
            _ => {}
        }
        *self.get(part) = new;
        self.save()
    }
}

/// 本体が報告する出力が、送った表どおりになるまで待つ。
fn confirm(ch: &Channel, part: Part, table: &cooling::Table, wait: Duration) -> HubResult<()> {
    let end = Instant::now() + wait;
    let mut seen = "不明".to_string();
    loop {
        std::thread::sleep(wait.min(Duration::from_millis(300)));
        drain(ch);
        match status(ch) {
            Ok(v) => {
                let (rpm, duty) = match part {
                    Part::Pump => (v[1], v[2]),
                    Part::Fan => (v[3], v[4]),
                };
                if let (Some(t), Some(d)) = (v[0], duty) {
                    seen = format!("{d:.0}%");
                    // 水温の端数の扱いが分からないので、1°C ぶんの幅は許す。
                    let lo = cooling::duty_at(table, t - 1.) as f32 - 2.;
                    let hi = cooling::duty_at(table, t + 1.) as f32 + 2.;
                    // ファンは止まっていても (未接続でも) 出力が合えばよい。ポンプは回っていること。
                    let turning = part == Part::Fan || rpm.is_some_and(|r| r > 0.);
                    if (lo..=hi).contains(&d) && turning {
                        return Ok(());
                    }
                    if !turning {
                        seen = "回転数 0".into();
                    }
                }
            }
            Err(HubError::Disconnected) => return Err(HubError::Disconnected),
            Err(_) => {}
        }
        if Instant::now() >= end {
            return Err(HubError::Protocol(format!(
                "{}の設定を送りましたが、変わったことを確かめられません (今の出力: {seen})。\
                 NZXT CAM が動いていたら終了してから試してください",
                part.name()
            )));
        }
    }
}

/// 報告の開始 (0.5 秒間隔) と初期化。
fn start(ch: &Channel) -> HubResult<()> {
    ch.send_report(0x70, &[0x02, 0x01, 0xB8, 0x01])
        .map_err(lost)?;
    ch.send_report(0x70, &[0x01]).map_err(lost)
}

pub fn open(dev: hidapi::HidDevice, mut info: DeviceInfo) -> HubResult<KrakenDriver> {
    let ch = Channel::open(dev, REPORT_LEN, REPORT_LEN);
    // 版が読めなくても監視はできるので、失敗しても開く。
    info.firmware = ask(&ch, FW_REQ, &[0x01]).ok().and_then(|r| firmware(&r));
    let key = info.serial.clone().unwrap_or_else(|| info.id.0.clone());
    Ok(KrakenDriver {
        cool: Mutex::new(Cool::load(saved::file("kraken.json"), key)),
        ch,
        info,
        last_upload: Mutex::new(None),
        stored: Mutex::new(vec![]),
    })
}

/// `[req, args…]` を送り、その応答 `[req + 1, args[0], …]` を待つ。別の応答は読み飛ばす。
pub(crate) fn ask(ch: &Channel, req: u8, args: &[u8]) -> HubResult<Vec<u8>> {
    ask_for(ch, req, args, REPLY_WAIT)
}

pub(crate) fn ask_for(ch: &Channel, req: u8, args: &[u8], wait: Duration) -> HubResult<Vec<u8>> {
    ch.send_report(req, args).map_err(lost)?;
    let end = Instant::now() + wait;
    loop {
        let left = end.saturating_duration_since(Instant::now()).as_millis() as i32;
        if left <= 0 {
            return Err(no_reply());
        }
        match ch.recv(left) {
            Ok(r) if r.first() == Some(&(req + 1)) && r.get(1) == args.first() => return Ok(r),
            Ok(_) => {}
            Err(HubError::Protocol(_)) => return Err(no_reply()),
            Err(e) => return Err(lost(e)),
        }
    }
}

/// 読み書きそのものの失敗 = ハンドルが死んでいる (抜けた・スリープ復帰後)。開き直させる。
pub(crate) fn lost(e: HubError) -> HubError {
    match e {
        HubError::Io(_) => HubError::Disconnected,
        e => e,
    }
}

fn no_reply() -> HubError {
    HubError::Protocol(
        "クーラーから返事がありません。NZXT CAM が動いていたら終了してから試してください".into(),
    )
}

/// 溜まっている古い応答を捨てる (時間切れの後に遅れて届いた分を次の値と取り違えない)。
pub(crate) fn drain(ch: &Channel) {
    for _ in 0..64 {
        if ch.recv(0).is_err() {
            break;
        }
    }
}

/// 状態を 1 回読む。電源投入やスリープ復帰の直後は初期化するまで返事をしないことが
/// あるので、返事が無いときだけ報告の開始命令 (0.5 秒間隔) を送ってもう一度聞く。
fn status(ch: &Channel) -> HubResult<Vec<Option<f32>>> {
    let r = match ask(ch, STATUS_REQ, &[0x01]) {
        Err(HubError::Protocol(_)) => {
            start(ch)?;
            ask(ch, STATUS_REQ, &[0x01])?
        }
        r => r?,
    };
    parse_status(&r).ok_or_else(|| HubError::Protocol("状態の応答が短すぎます".into()))
}

/// `sensors()` と同じ並び: 水温, ポンプ rpm, ポンプ %, ファン rpm, ファン %。
fn parse_status(r: &[u8]) -> Option<Vec<Option<f32>>> {
    if r.len() < 26 {
        return None;
    }
    let rpm = |lo: usize| Some(u16::from_le_bytes([r[lo], r[lo + 1]]) as f32);
    // FF FF = 本体が水温を読めていない。
    let temp = (r[15..17] != [0xFF, 0xFF]).then(|| r[15] as f32 + r[16] as f32 / 10.);
    Some(vec![
        temp,
        rpm(17),
        Some(r[19] as f32),
        rpm(23),
        Some(r[25] as f32),
    ])
}

fn firmware(r: &[u8]) -> Option<String> {
    let v = r.get(0x11..0x14)?;
    Some(format!("{}.{}.{}", v[0], v[1], v[2]))
}

impl DeviceDriver for KrakenDriver {
    fn info(&self) -> DeviceInfo {
        self.info.clone()
    }

    fn caps(&self) -> Capabilities {
        Capabilities {
            sensors: SensorSpec::cooler(),
            settings: [SettingSpec::cooling(), SettingSpec::lcd()].concat(),
            actions: ActionSpec::lcd(),
            ..Capabilities::empty()
        }
    }

    fn read(&self) -> HubResult<DeviceState> {
        self.sensors()?;
        // 液晶が答えなくても、水温と回転数は見られるようにする。
        let mut settings = lcd::info(&self.ch)
            .map(|(b, o)| lcd_state(b, o))
            .unwrap_or_default();
        let mut cool = self.cool.lock().unwrap_or_else(|p| p.into_inner());
        for part in Part::ALL {
            settings.extend(cool.get(part).settings(part));
        }
        Ok(DeviceState {
            profile: ProfileState::default(),
            settings,
            mouse: None,
            keyboard: None,
            lighting: BTreeMap::new(),
            peq: None,
        })
    }

    fn apply(&self, change: &Change) -> HubResult<()> {
        let Change::Setting { id, value } = change else {
            return Err(HubError::Unsupported("設定の変更"));
        };
        drain(&self.ch);
        let part = Part::ALL
            .into_iter()
            .find(|p| [p.mode_id(), p.fixed_id()].contains(&id.as_str()));
        if let Some(part) = part {
            let mut cool = self.cool.lock().unwrap_or_else(|p| p.into_inner());
            return cool.apply(&self.ch, part, id, value, SETTLE);
        }
        // 明るさと向きは 1 つの命令で送るので、変えない方は今の値のまま返す。
        let (b, o) = lcd::info(&self.ch)?;
        let v = value.as_num();
        let (b, o) = match id.as_str() {
            "lcd_brightness" => (v.clamp(0., 100.) as u8, o),
            "lcd_orientation" => (b, value.as_choice().clamp(0, 3) as u8),
            _ => return Err(HubError::Unsupported("設定の変更")),
        };
        lcd::set_info(&self.ch, b, o)
    }

    fn run_action(&self, id: &str, file: Option<&Path>) -> HubResult<ActionOutcome> {
        let message = match id {
            "lcd_liquid" => {
                drain(&self.ch);
                lcd::show_liquid(&self.ch)?;
                "液晶を水温の表示に戻しました".into()
            }
            "lcd_image" => {
                let path = file.ok_or(HubError::Invalid("画像が選ばれていません".into()))?;
                self.show_picture(path)?
            }
            _ => return Err(HubError::Unsupported("この操作")),
        };
        Ok(ActionOutcome {
            message: Some(message),
            reload: false,
        })
    }

    fn sensors(&self) -> HubResult<Vec<Option<f32>>> {
        drain(&self.ch);
        let v = status(&self.ch)?;
        let mut cool = self.cool.lock().unwrap_or_else(|p| p.into_inner());
        cool.restore(&self.ch)?;
        Ok(v)
    }
}

impl KrakenDriver {
    fn show_picture(&self, path: &Path) -> HubResult<String> {
        drain(&self.ch);
        let (_, orientation) = lcd::info(&self.ch)?;
        let key = picture_key(path, orientation)?;
        let mut stored = self.stored.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(i) = stored.iter().position(|s| s.key == key) {
            if lcd::show_stored(&self.ch, &stored[i])? {
                return Ok("液晶の表示を切り替えました".into());
            }
            stored.remove(i);
        }
        let mut last = self.last_upload.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(wait) = last.and_then(|t| lcd::COOLDOWN.checked_sub(t.elapsed())) {
            return Err(HubError::Protocol(format!(
                "続けて送ると本体に負担がかかります。あと {} 秒待ってください",
                wait.as_secs() + 1
            )));
        }
        let pic = lcd::prepare(path, orientation)?;
        // 口が開けないなら、本体の画像メモリには触らない。
        let mut bulk = lcd::open_bulk(self.info.vid, self.info.pid)?;
        let sent = lcd::upload(&self.ch, &mut bulk, &pic, key, &mut stored);
        *last = Some(Instant::now());
        sent?;
        // 送った直後に落ちていないか確かめる。
        std::thread::sleep(Duration::from_millis(500));
        drain(&self.ch);
        status(&self.ch).map_err(|_| {
            HubError::Protocol(
                "画像を送ったあと、クーラーが応答しなくなりました。パソコンの電源を切り、\
                 電源ユニットのスイッチも 30 秒ほど切ってから入れ直してください"
                    .into(),
            )
        })?;
        Ok(match (pic.animated(), pic.step) {
            (false, _) => "画像を液晶に表示しました".into(),
            (true, 1) => "GIF を液晶に表示しました".into(),
            (true, n) => format!("GIF を表示しました (長いのでコマを 1/{n} に減らしました)"),
        })
    }
}

/// 同じ画像を同じ向きで出すなら同じ値。
fn picture_key(path: &Path, orientation: u8) -> HubResult<u64> {
    use std::hash::{DefaultHasher, Hasher};
    let bytes =
        std::fs::read(path).map_err(|e| HubError::Invalid(format!("画像を読めません ({e})")))?;
    let mut h = DefaultHasher::new();
    h.write(&bytes);
    h.write_u8(orientation);
    Ok(h.finish())
}

fn lcd_state(brightness: u8, orientation: u8) -> BTreeMap<String, SettingValue> {
    [
        (
            "lcd_brightness".to_string(),
            SettingValue::Num(brightness as f32),
        ),
        (
            "lcd_orientation".to_string(),
            SettingValue::Choice(orientation as _),
        ),
    ]
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 水温 24.3°C / ポンプ 873rpm 20% / ファン停止。
    fn reply() -> Vec<u8> {
        let mut r = vec![0u8; REPORT_LEN];
        r[0] = STATUS_REQ + 1;
        r[1] = 0x01;
        r[15] = 24;
        r[16] = 3;
        r[17..19].copy_from_slice(&873u16.to_le_bytes());
        r[19] = 20;
        r
    }

    #[test]
    fn status_is_read_without_touching_settings() {
        let ch = Channel::mock();
        ch.mock_reply(&[FW_REQ + 1, 0x01]); // 別の応答が混ざっても読み飛ばす
        ch.mock_reply(&reply());
        let v = status(&ch).unwrap();
        assert_eq!(v, [Some(24.3), Some(873.), Some(20.), Some(0.), Some(0.)]);
        assert_eq!(v.len(), SensorSpec::cooler().len());
        // 送ったのは状態の問い合わせだけ。
        assert_eq!(ch.mock_sent(), [vec![STATUS_REQ, 0x01]]);
    }

    #[test]
    fn silent_cooler_is_started_once_then_reported() {
        let ch = Channel::mock();
        let e = status(&ch).unwrap_err();
        assert!(e.to_string().contains("NZXT CAM"), "{e}");
        let ids: Vec<u8> = ch.mock_sent().iter().map(|r| r[0]).collect();
        assert_eq!(ids, [STATUS_REQ, 0x70, 0x70, STATUS_REQ]);
    }

    fn temp_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("devhub-cool-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("kraken.json")
    }

    fn status_of(temp: u8, pump_rpm: u16, pump: u8, fan: u8) -> Vec<u8> {
        let mut r = reply();
        r[15] = temp;
        r[17..19].copy_from_slice(&pump_rpm.to_le_bytes());
        r[19] = pump;
        r[25] = fan;
        r
    }

    const NOW: Duration = Duration::ZERO;

    /// 何も選んでいなければ 1 バイトも送らない。
    #[test]
    fn untouched_cooling_is_never_written() {
        let ch = Channel::mock();
        let file = temp_file("none");
        let mut c = Cool::load(Some(file.clone()), "a".into());
        c.restore(&ch).unwrap();
        let v = SettingValue::Num(80.);
        c.apply(&ch, Part::Pump, "pump_fixed", &v, NOW).unwrap();
        assert!(ch.mock_sent().is_empty());
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn chosen_mode_is_sent_checked_saved_and_restored() {
        let file = temp_file("mode");
        let ch = Channel::mock();
        let mut c = Cool::load(Some(file.clone()), "a".into());
        ch.mock_keep_next_drain();
        ch.mock_reply(&status_of(30, 1900, 60, 40));
        let v = SettingValue::Choice(cooling::mode::QUIET);
        c.apply(&ch, Part::Pump, "pump_mode", &v, NOW).unwrap();
        let table = Part::Pump.table(cooling::mode::QUIET, 0).unwrap();
        let mut want = vec![SPEED_REQ, 1, 1, 0];
        want.extend_from_slice(&table);
        assert_eq!(want.len(), 44);
        let sent = ch.mock_sent();
        let ids: Vec<u8> = sent.iter().map(|r| r[0]).collect();
        assert_eq!(ids, [0x70, 0x70, SPEED_REQ, STATUS_REQ]);
        assert_eq!(sent[2], want);

        // 開き直すと、選んだ方だけを 1 回送る。
        let ch = Channel::mock();
        let mut c = Cool::load(Some(file.clone()), "a".into());
        c.restore(&ch).unwrap();
        c.restore(&ch).unwrap();
        assert_eq!(ch.mock_sent().len(), 3);
        assert_eq!(ch.mock_sent()[2], want);
        // 別の機器には送らない。
        let ch = Channel::mock();
        Cool::load(Some(file.clone()), "b".into())
            .restore(&ch)
            .unwrap();
        assert!(ch.mock_sent().is_empty());
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn fan_uses_its_own_channel() {
        let file = temp_file("fan");
        let ch = Channel::mock();
        let mut c = Cool::load(Some(file.clone()), "a".into());
        ch.mock_keep_next_drain();
        ch.mock_reply(&status_of(30, 1900, 60, 63));
        let v = SettingValue::Choice(cooling::mode::PERFORMANCE);
        c.apply(&ch, Part::Fan, "fan_mode", &v, NOW).unwrap();
        assert_eq!(ch.mock_sent()[2][..4], [SPEED_REQ, 2, 1, 1]);
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    /// 出力が変わらない・ポンプが回っていないなら、成功にせず控えもしない。
    #[test]
    fn unconfirmed_change_is_reported_and_not_saved() {
        for (r, text) in [
            (status_of(30, 1900, 35, 40), "35%"),
            (status_of(30, 0, 60, 40), "回転数 0"),
        ] {
            let file = temp_file(&format!("bad{}", r[19]));
            let ch = Channel::mock();
            let mut c = Cool::load(Some(file.clone()), "a".into());
            ch.mock_keep_next_drain();
            ch.mock_reply(&r);
            let v = SettingValue::Choice(cooling::mode::QUIET);
            let e = c.apply(&ch, Part::Pump, "pump_mode", &v, NOW).unwrap_err();
            assert!(e.to_string().contains(text), "{e}");
            assert_eq!(c.pump, Choice::initial(Part::Pump));
            assert!(!file.exists());
        }
    }

    /// 控えのファイルが壊れていたり手で書き換えられていても、下限は守る。
    #[test]
    fn edited_file_cannot_go_below_the_floor() {
        let file = temp_file("edit");
        let v = serde_json::json!({"pump_mode": 4, "pump_fixed": 0, "fan_mode": "x"});
        saved::save(&file, "a", v).unwrap();
        let ch = Channel::mock();
        let mut c = Cool::load(Some(file.clone()), "a".into());
        c.restore(&ch).unwrap();
        let sent = ch.mock_sent();
        assert_eq!(sent.len(), 3);
        assert!(sent[2][4..].iter().all(|d| *d >= cooling::PUMP_MIN));
        assert_eq!(sent[2][43], 100);
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn dead_handle_asks_for_reopen() {
        assert!(matches!(
            lost(HubError::Io("x".into())),
            HubError::Disconnected
        ));
    }

    #[test]
    fn broken_temperature_and_short_reply() {
        let mut r = reply();
        r[15] = 0xFF;
        r[16] = 0xFF;
        assert_eq!(parse_status(&r).unwrap()[0], None);
        assert_eq!(parse_status(&r[..20]), None);
    }

    #[test]
    fn firmware_version() {
        let mut r = vec![0u8; REPORT_LEN];
        r[0x11..0x14].copy_from_slice(&[1, 2, 3]);
        assert_eq!(firmware(&r).as_deref(), Some("1.2.3"));
        assert_eq!(firmware(&r[..0x12]), None);
    }
}
