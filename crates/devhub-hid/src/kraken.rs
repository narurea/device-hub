//! NZXT Kraken (液晶つき簡易水冷) — 水温・ポンプ・ファンの**読み取りだけ**。
//!
//! report ID つきの 64B HID レポート。`[74 01]` を送ると `[75 01 …]` が 1 件返る
//! (docs/PROTOCOL_NOTES.md §8)。ポンプ/ファンの出力・液晶・照明を変える命令は送らない。

use crate::transport::Channel;
use devhub_core::backend::*;
use devhub_core::model::*;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

const REPORT_LEN: usize = 64;
/// 1 回の問い合わせで応答を待つ上限。
const REPLY_WAIT: Duration = Duration::from_millis(400);

const STATUS_REQ: u8 = 0x74;
const STATUS_REPLY: u8 = 0x75;
const FW_REQ: u8 = 0x10;
const FW_REPLY: u8 = 0x11;

pub struct KrakenDriver {
    ch: Channel,
    info: DeviceInfo,
}

pub fn open(dev: hidapi::HidDevice, mut info: DeviceInfo) -> HubResult<KrakenDriver> {
    let ch = Channel::open(dev, REPORT_LEN, REPORT_LEN);
    // 版が読めなくても監視はできるので、失敗しても開く。
    info.firmware = ask(&ch, FW_REQ, &[0x01], FW_REPLY)
        .ok()
        .and_then(|r| firmware(&r));
    Ok(KrakenDriver { ch, info })
}

/// `[req, args…]` を送り、report ID が `reply` の応答を待つ。別の応答は読み飛ばす。
fn ask(ch: &Channel, req: u8, args: &[u8], reply: u8) -> HubResult<Vec<u8>> {
    ch.send_report(req, args).map_err(lost)?;
    let end = Instant::now() + REPLY_WAIT;
    loop {
        let left = end.saturating_duration_since(Instant::now()).as_millis() as i32;
        if left <= 0 {
            return Err(no_reply());
        }
        match ch.recv(left) {
            Ok(r) if r.first() == Some(&reply) => return Ok(r),
            Ok(_) => {}
            Err(HubError::Protocol(_)) => return Err(no_reply()),
            Err(e) => return Err(lost(e)),
        }
    }
}

/// 読み書きそのものの失敗 = ハンドルが死んでいる (抜けた・スリープ復帰後)。開き直させる。
fn lost(e: HubError) -> HubError {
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
fn drain(ch: &Channel) {
    for _ in 0..64 {
        if ch.recv(0).is_err() {
            break;
        }
    }
}

/// 状態を 1 回読む。電源投入やスリープ復帰の直後は初期化するまで返事をしないことが
/// あるので、返事が無いときだけ報告の開始命令 (0.5 秒間隔) を送ってもう一度聞く。
fn status(ch: &Channel) -> HubResult<Vec<Option<f32>>> {
    let r = match ask(ch, STATUS_REQ, &[0x01], STATUS_REPLY) {
        Err(HubError::Protocol(_)) => {
            ch.send_report(0x70, &[0x02, 0x01, 0xB8, 0x01])
                .map_err(lost)?;
            ch.send_report(0x70, &[0x01]).map_err(lost)?;
            ask(ch, STATUS_REQ, &[0x01], STATUS_REPLY)?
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
            ..Capabilities::empty()
        }
    }

    /// 書ける設定はまだ無い。通信できることだけ確かめる。
    fn read(&self) -> HubResult<DeviceState> {
        self.sensors()?;
        Ok(DeviceState {
            profile: ProfileState::default(),
            settings: BTreeMap::new(),
            mouse: None,
            keyboard: None,
            lighting: BTreeMap::new(),
            peq: None,
        })
    }

    fn apply(&self, _change: &Change) -> HubResult<()> {
        Err(HubError::Unsupported("設定の変更"))
    }

    fn sensors(&self) -> HubResult<Vec<Option<f32>>> {
        drain(&self.ch);
        status(&self.ch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 水温 24.3°C / ポンプ 873rpm 20% / ファン停止。
    fn reply() -> Vec<u8> {
        let mut r = vec![0u8; REPORT_LEN];
        r[0] = STATUS_REPLY;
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
        ch.mock_reply(&[FW_REPLY, 0x01]); // 別の応答が混ざっても読み飛ばす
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
