//! NZXT Kraken の液晶 (640×640): 明るさ・向き・水温表示・画像 / GIF。
//!
//! 画像の中身だけは HID ではなく、別インターフェースのバルク OUT (EP 0x02、Windows では
//! OS 付属の WinUSB) へ送る。手順は docs/PROTOCOL_NOTES.md §8。
//!
//! 受け入れを断られたまま画像を流したり、続けて何度も送ったりすると、本体が更新待ち
//! (1e71:3011) に落ちて電源を抜くまで戻らないという報告がある。そのため
//! - 置き場所の確保に本体が「OK」と答えたときだけバルクへ流す
//! - 断られたら全消去して 1 回だけやり直し、それでも駄目なら流さずにやめる
//! 送信の間隔は空けない (利用者の判断。公式アプリも続けて送る)。

use crate::kraken::{ask, ask_for, drain, lost};
use crate::transport::Channel;
use devhub_core::backend::{HubError, HubResult};
use image::codecs::gif::{GifDecoder, GifEncoder, Repeat};
use image::codecs::webp::WebPDecoder;
use image::{imageops, AnimationDecoder, Delay, DynamicImage, Frame, Rgba, RgbaImage};
use std::io::{self, BufReader, Write};
use std::path::Path;
use std::time::Duration;

/// 液晶の一辺。
pub const SIDE: u32 = 640;

/// 本体の画像用メモリ (KiB)。
const MEMORY: u32 = 24320;
/// 変換後の GIF の上限。
const GIF_MAX: usize = 20 * 1024 * 1024;
/// 長い GIF はコマをここまで間引く (1/8)。
const MAX_STEP: usize = 8;
/// 画像の置き場所の数。
const SLOTS: u8 = 16;
const CHUNK: usize = 2 * 1024 * 1024;
const BULK_OUT: u8 = 0x02;
/// バルク転送の先頭につく固定の印。後ろに種類と長さ (各 LE32) が続く。
const MAGIC: [u8; 12] = [
    0x12, 0xFA, 0x01, 0xE8, 0xAB, 0xCD, 0xEF, 0x98, 0x76, 0x54, 0x32, 0x10,
];

const MODE_LIQUID: u8 = 2;
const MODE_IMAGE: u8 = 4;

// ------------------------------------------------------------------ 明るさ・向き

/// 今の (明るさ %, 向き 0..=3 = 90° 単位)。
pub fn info(ch: &Channel) -> HubResult<(u8, u8)> {
    let r = ask(ch, 0x30, &[0x01])?;
    match (r.get(0x18), r.get(0x1A)) {
        (Some(b), Some(o)) => Ok(((*b).min(100), o & 3)),
        _ => Err(HubError::Protocol("液晶の応答が短すぎます".into())),
    }
}

pub fn set_info(ch: &Channel, brightness: u8, orientation: u8) -> HubResult<()> {
    ch.send_report(
        0x30,
        &[0x02, 0x01, brightness.min(100), 0, 0, 1, orientation & 3],
    )
    .map_err(lost)
}

/// 本体内蔵の水温表示に戻す。
pub fn show_liquid(ch: &Channel) -> HubResult<()> {
    if switch(ch, MODE_LIQUID, 0)? {
        Ok(())
    } else {
        Err(HubError::Protocol(
            "本体が表示の切り替えを断りました".into(),
        ))
    }
}

fn accepted(r: &[u8]) -> bool {
    r.get(14) == Some(&1)
}

fn switch(ch: &Channel, mode: u8, slot: u8) -> HubResult<bool> {
    let r = ask_for(ch, 0x38, &[0x01, mode, slot], Duration::from_secs(2))?;
    Ok(accepted(&r))
}

// ------------------------------------------------------------------ 画像の用意

/// 液晶へ送れる形にした画像。
#[derive(Debug)]
pub struct Picture {
    /// 1 = GIF ファイル / 2 = 生の RGBX。
    kind: u8,
    data: Vec<u8>,
    /// GIF のコマを 1/step に間引いた。
    pub step: usize,
}

impl Picture {
    pub fn animated(&self) -> bool {
        self.kind == 1
    }
}

fn bad_image(e: impl std::fmt::Display) -> HubError {
    HubError::Invalid(format!("画像を読めません ({e})"))
}

/// PNG / JPEG / GIF / WebP を開き、中央を正方形に切り出して液晶の大きさと向きに合わせる。
pub fn prepare(path: &Path, orientation: u8) -> HubResult<Picture> {
    let reader = image::ImageReader::open(path)
        .and_then(|r| r.with_guessed_format())
        .map_err(bad_image)?;
    use image::ImageFormat::{Gif, WebP};
    if matches!(reader.format(), Some(Gif | WebP)) {
        let bytes = std::fs::read(path).map_err(bad_image)?;
        if moves(&bytes)? {
            return prepare_gif(&bytes, orientation, SIDE, GIF_MAX);
        }
    }
    let img = reader.decode().map_err(bad_image)?;
    Ok(prepare_static(&img, orientation))
}

fn prepare_static(img: &DynamicImage, orientation: u8) -> Picture {
    let mut data = fit(&img.to_rgba8(), orientation, SIDE).into_raw();
    // 4 バイト目は使われない。
    data.chunks_exact_mut(4).for_each(|p| p[3] = 0);
    Picture {
        kind: 2,
        data,
        step: 1,
    }
}

/// 中央を正方形に切り出し → 縮小 → 黒地に重ねる → 向きに合わせて回す。
/// 本体は画像を回してくれないので、向きの分はこちらで回しておく。
fn fit(src: &RgbaImage, orientation: u8, side: u32) -> RgbaImage {
    let (w, h) = src.dimensions();
    let s = w.min(h).max(1);
    let crop = imageops::crop_imm(src, (w - s.min(w)) / 2, (h - s.min(h)) / 2, s, s);
    let mut out = imageops::resize(&*crop, side, side, imageops::FilterType::Triangle);
    for Rgba([r, g, b, a]) in out.pixels_mut() {
        let k = *a as u16;
        for c in [r, g, b] {
            *c = (*c as u16 * k / 255) as u8;
        }
        *a = 255;
    }
    match orientation & 3 {
        1 => imageops::rotate90(&out),
        2 => imageops::rotate180(&out),
        3 => imageops::rotate270(&out),
        _ => out,
    }
}

fn is_webp(bytes: &[u8]) -> bool {
    image::guess_format(bytes).ok() == Some(image::ImageFormat::WebP)
}

fn webp(bytes: &[u8]) -> HubResult<WebPDecoder<io::Cursor<&[u8]>>> {
    WebPDecoder::new(io::Cursor::new(bytes)).map_err(bad_image)
}

/// 2 コマ以上あるか。
fn moves(bytes: &[u8]) -> HubResult<bool> {
    Ok(if is_webp(bytes) {
        webp(bytes)?.has_animation()
    } else {
        gif_frames(bytes)?.take(2).count() > 1
    })
}

/// 動く画像 (GIF / WebP) のコマ。前のコマに重ねたあとの絵が出てくる。
fn gif_frames(bytes: &[u8]) -> HubResult<image::Frames<'_>> {
    if is_webp(bytes) {
        return Ok(webp(bytes)?.into_frames());
    }
    Ok(GifDecoder::new(BufReader::new(io::Cursor::new(bytes)))
        .map_err(bad_image)?
        .into_frames())
}

/// 上限を超えたら書き込みを止める入れ物。
struct Capped<'a> {
    buf: &'a mut Vec<u8>,
    cap: usize,
    over: &'a mut bool,
}

impl Write for Capped<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if self.buf.len() + b.len() > self.cap {
            *self.over = true;
            return Err(io::Error::other("too large"));
        }
        self.buf.extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// 動く画像を液晶用の GIF に作り直す。`cap` に収まらなければ、再生の速さを保ったままコマを間引く。
fn prepare_gif(bytes: &[u8], orientation: u8, side: u32, cap: usize) -> HubResult<Picture> {
    let mut step = 1;
    while step <= MAX_STEP {
        match encode_gif(bytes, orientation, side, cap, step)? {
            Ok(data) => {
                return Ok(Picture {
                    kind: 1,
                    data,
                    step,
                })
            }
            // 入った割合から次の間引き方を決める。
            Err((fitted, total)) => {
                step = (step * total.div_ceil(fitted.max(1))).max(step + 1);
            }
        }
    }
    Err(HubError::Invalid(
        "GIF が長すぎて液晶のメモリに入りません。短いものを選んでください".into(),
    ))
}

/// 内側の `Err` = 入りきらなかった (入ったコマ数, 全コマ数)。
#[allow(clippy::type_complexity)]
fn encode_gif(
    bytes: &[u8],
    orientation: u8,
    side: u32,
    cap: usize,
    step: usize,
) -> HubResult<Result<Vec<u8>, (usize, usize)>> {
    let mut data = Vec::new();
    let mut over = false;
    let mut total = 0;
    let mut fitted = 0;
    {
        let out = Capped {
            buf: &mut data,
            cap,
            over: &mut over,
        };
        let mut enc = GifEncoder::new_with_speed(out, 10);
        let mut failed = enc.set_repeat(Repeat::Infinite).is_err();
        // 間引いたコマの表示時間は、残したコマに足す。
        let mut held: Option<(RgbaImage, u32)> = None;
        let mut put = |img: RgbaImage, ms: u32| {
            let delay = Delay::from_numer_denom_ms(ms, 1);
            enc.encode_frame(Frame::from_parts(img, 0, 0, delay))
        };
        for (i, f) in gif_frames(bytes)?.enumerate() {
            let f = f.map_err(bad_image)?;
            total += 1;
            if failed {
                continue; // 全体のコマ数だけ数える
            }
            let (n, d) = f.delay().numer_denom_ms();
            let ms = n / d.max(1);
            // 0〜10ms は「指定なし」。ブラウザーと同じ 100ms として扱う。
            let ms = if ms <= 10 { 100 } else { ms };
            if i % step == 0 {
                if let Some((img, ms)) = held.take() {
                    failed = put(img, ms).is_err();
                    fitted = if failed { fitted } else { i };
                }
                held = Some((fit(f.buffer(), orientation, side), ms));
            } else if let Some((_, t)) = &mut held {
                *t += ms;
            }
        }
        if let (false, Some((img, ms))) = (failed, held) {
            failed = put(img, ms).is_err();
        }
        drop(put);
        drop(enc);
        if failed && !over {
            return Err(HubError::Invalid("GIF を変換できませんでした".into()));
        }
    }
    Ok(if over { Err((fitted, total)) } else { Ok(data) })
}

// ------------------------------------------------------------------ 送信

/// バルク OUT。テストでは記録するだけのものに差し替える。
pub trait Bulk {
    fn write(&mut self, data: &[u8]) -> HubResult<()>;
}

pub struct UsbBulk(nusb::Endpoint<nusb::transfer::Bulk, nusb::transfer::Out>);

/// 画像用の口を開く。**本体に何か頼む前に**呼び、開けなければ何もせずにやめる。
pub fn open_bulk(vid: u16, pid: u16) -> HubResult<UsbBulk> {
    use nusb::MaybeFuture;
    let e = |e: nusb::Error| {
        HubError::Io(format!(
            "液晶の画像用の口を開けません ({e})。NZXT CAM が動いていたら終了してから試してください"
        ))
    };
    let dev = nusb::list_devices()
        .wait()
        .map_err(e)?
        .find(|d| d.vendor_id() == vid && d.product_id() == pid)
        .ok_or(HubError::Disconnected)?
        .open()
        .wait()
        .map_err(e)?;
    let interface = dev
        .active_configuration()
        .ok()
        .and_then(|c| {
            c.interface_alt_settings()
                .find(|i| i.endpoints().any(|p| p.address() == BULK_OUT))
                .map(|i| i.interface_number())
        })
        .ok_or_else(|| HubError::Io("液晶の画像用の口が見つかりません".into()))?;
    let i = dev.claim_interface(interface).wait().map_err(e)?;
    Ok(UsbBulk(i.endpoint(BULK_OUT).map_err(e)?))
}

impl Bulk for Box<dyn Bulk> {
    fn write(&mut self, data: &[u8]) -> HubResult<()> {
        (**self).write(data)
    }
}

impl Bulk for UsbBulk {
    fn write(&mut self, data: &[u8]) -> HubResult<()> {
        self.0
            .transfer_blocking(data.to_vec().into(), Duration::from_secs(10))
            .into_result()
            .map(|_| ())
            .map_err(|e| HubError::Io(format!("液晶への送信: {e}")))
    }
}

/// 使用中の置き場所。開始と大きさは KiB。
#[derive(Clone, Copy, Debug, PartialEq)]
struct Slot {
    start: u32,
    size: u32,
}

fn slot_info(ch: &Channel, index: u8) -> HubResult<Option<Slot>> {
    let r = ask(ch, 0x30, &[0x04, index])?;
    if r.len() < 21 {
        return Err(HubError::Protocol("液晶の応答が短すぎます".into()));
    }
    let le = |at: usize| u16::from_le_bytes([r[at], r[at + 1]]) as u32;
    Ok(r[15..].iter().any(|b| *b != 0).then(|| Slot {
        start: le(17),
        size: le(19),
    }))
}

/// 空いている番号と、`need` KiB が他とぶつからずに入る先頭。
fn place(slots: &[Option<Slot>], need: u32) -> Option<(u8, u32)> {
    let index = slots.iter().position(|s| s.is_none())? as u8;
    let mut used: Vec<Slot> = slots.iter().flatten().copied().collect();
    used.sort_by_key(|s| s.start);
    let mut at = 0;
    for s in used {
        if s.start >= at + need {
            break;
        }
        at = at.max(s.start + s.size);
    }
    (at + need <= MEMORY).then_some((index, at))
}

/// 置き場所を確保する。`false` = 本体が断った。
fn reserve(ch: &Channel, index: u8, start: u32, need: u32) -> HubResult<bool> {
    if !accepted(&ask(ch, 0x32, &[0x02, index])?) {
        return Ok(false);
    }
    let [s0, s1] = (start as u16).to_le_bytes();
    let [n0, n1] = (need as u16).to_le_bytes();
    let r = ask(ch, 0x32, &[0x01, index, index + 1, s0, s1, n0, n1, 0x01])?;
    Ok(accepted(&r))
}

/// 本体のメモリに残っている、この接続で送った画像。
#[derive(Clone, Debug, PartialEq)]
pub struct Stored {
    /// 元の画像と向きを表す値 (呼び側が決める)。
    pub key: u64,
    index: u8,
    slot: Slot,
}

impl Stored {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "key": self.key,
            "index": self.index,
            "start": self.slot.start,
            "size": self.slot.size,
        })
    }

    pub fn from_json(v: &serde_json::Value) -> Option<Self> {
        let n = |k: &str| v[k].as_u64();
        Some(Self {
            key: n("key")?,
            index: n("index").filter(|i| *i < SLOTS as u64)? as u8,
            slot: Slot {
                start: n("start")? as u32,
                size: n("size")? as u32,
            },
        })
    }
}

/// 前に送った画像がまだ本体にあれば、送り直さずに表示を切り替える。`false` = もう無い。
pub fn show_stored(ch: &Channel, s: &Stored) -> HubResult<bool> {
    drain(ch);
    Ok(slot_info(ch, s.index)? == Some(s.slot) && switch(ch, MODE_IMAGE, s.index)?)
}

/// 画像を送って表示する。`stored` は本体に残っている画像の控え (全消去したら空にする)。
pub fn upload(
    ch: &Channel,
    bulk: &mut dyn Bulk,
    pic: &Picture,
    key: u64,
    stored: &mut Vec<Stored>,
) -> HubResult<()> {
    let need = (MAGIC.len() + 8 + pic.data.len()).div_ceil(1024) as u32;
    if need > MEMORY {
        return Err(HubError::Invalid(
            "画像が大きすぎて液晶のメモリに入りません".into(),
        ));
    }
    drain(ch);
    ask(ch, 0x36, &[0x03])?;
    let mut slot = None;
    let now: Vec<_> = (0..SLOTS)
        .map(|i| slot_info(ch, i))
        .collect::<HubResult<_>>()?;
    if let Some((i, start)) = place(&now, need) {
        if reserve(ch, i, start, need)? {
            slot = Some((i, start));
        }
    }
    let (slot, start) = match slot {
        Some(s) => s,
        None => {
            // 満杯か、断られた。表示中の画像を外してから全部消し、先頭から 1 回だけやり直す。
            stored.clear();
            show_liquid(ch)?;
            for i in 0..SLOTS {
                ask(ch, 0x32, &[0x02, i])?;
            }
            if !reserve(ch, 0, 0, need)? {
                return Err(HubError::Protocol(
                    "本体が画像の受け入れを断りました。少し待ってからもう一度試してください".into(),
                ));
            }
            (0, 0)
        }
    };
    stored.retain(|s| s.index != slot);
    ask(ch, 0x36, &[0x01, slot])?;
    let sent = send_body(bulk, pic);
    // 途中で失敗しても、転送の終わりは必ず伝える。
    ch.send_report(0x36, &[0x02]).map_err(lost)?;
    if let Err(e) = sent {
        let _ = show_liquid(ch);
        return Err(e);
    }
    if !switch(ch, MODE_IMAGE, slot)? {
        let _ = show_liquid(ch);
        return Err(HubError::Protocol(
            "画像は送りましたが、本体が表示に切り替えませんでした".into(),
        ));
    }
    stored.push(Stored {
        key,
        index: slot,
        slot: Slot { start, size: need },
    });
    Ok(())
}

fn send_body(bulk: &mut dyn Bulk, pic: &Picture) -> HubResult<()> {
    let mut head = MAGIC.to_vec();
    head.extend((pic.kind as u32).to_le_bytes());
    head.extend((pic.data.len() as u32).to_le_bytes());
    bulk.write(&head)?;
    pic.data.chunks(CHUNK).try_for_each(|c| bulk.write(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Rec {
        got: Vec<Vec<u8>>,
        fail: bool,
    }
    impl Bulk for Rec {
        fn write(&mut self, d: &[u8]) -> HubResult<()> {
            if self.fail {
                return Err(HubError::Io("x".into()));
            }
            self.got.push(d.to_vec());
            Ok(())
        }
    }

    fn reply(ch: &Channel, id: u8, sub: u8, ok: bool) {
        let mut r = [0u8; 64];
        (r[0], r[1], r[14]) = (id, sub, ok as u8);
        ch.mock_reply(&r);
    }
    fn empty_slots(ch: &Channel) {
        for _ in 0..SLOTS {
            reply(ch, 0x31, 0x04, false);
        }
    }
    fn pic() -> Picture {
        Picture {
            kind: 2,
            data: vec![7; 5000],
            step: 1,
        }
    }
    /// `drain` は溜まった応答を捨てるので、テストでは捨てる分を先に尽きさせられない。
    /// 代わりに `upload` の drain 以降を同じ順で流す。
    fn run(ch: &Channel, bulk: &mut Rec) -> HubResult<Vec<Stored>> {
        ch.mock_keep_next_drain();
        let mut kept = vec![];
        upload(ch, bulk, &pic(), 9, &mut kept).map(|_| kept)
    }
    fn starts(ch: &Channel) -> bool {
        ch.mock_sent().iter().any(|s| s[..2] == [0x36, 0x01])
    }

    #[test]
    fn upload_happy_path() {
        let ch = Channel::mock();
        let mut b = Rec::default();
        reply(&ch, 0x37, 0x03, false);
        empty_slots(&ch);
        reply(&ch, 0x33, 0x02, true);
        reply(&ch, 0x33, 0x01, true);
        reply(&ch, 0x37, 0x01, true);
        reply(&ch, 0x39, 0x01, true);
        let kept = run(&ch, &mut b).unwrap();
        assert_eq!(b.got.len(), 2);
        assert_eq!(b.got[0][..12], MAGIC);
        assert_eq!(b.got[0][12..], [2, 0, 0, 0, 0x88, 0x13, 0, 0]);
        let sent = ch.mock_sent();
        // 5020 バイト = 5 KiB を番号 0・先頭 0 に。
        assert!(sent.contains(&vec![0x32, 0x01, 0, 1, 0, 0, 5, 0, 1]));
        assert_eq!(sent[sent.len() - 2], [0x36, 0x02]);
        assert_eq!(sent[sent.len() - 1], [0x38, 0x01, 0x04, 0]);

        // もう一度選んだら、本体に残っている方へ切り替えるだけ。
        let slot = |size: u8| {
            let mut r = [0u8; 64];
            (r[0], r[1], r[16], r[19]) = (0x31, 0x04, 1, size);
            ch.mock_reply(&r);
            ch.mock_keep_next_drain();
        };
        slot(5);
        reply(&ch, 0x39, 0x01, true);
        assert!(show_stored(&ch, &kept[0]).unwrap());
        assert_eq!(ch.mock_sent().len(), sent.len() + 2);
        // 他のアプリが置き換えていたら使わない。
        slot(6);
        assert!(!show_stored(&ch, &kept[0]).unwrap());
    }

    #[test]
    fn refused_twice_never_streams() {
        let ch = Channel::mock();
        let mut b = Rec::default();
        reply(&ch, 0x37, 0x03, false);
        empty_slots(&ch);
        reply(&ch, 0x33, 0x02, true);
        reply(&ch, 0x33, 0x01, false); // 断られた
        reply(&ch, 0x39, 0x01, true); // 水温表示へ
        for _ in 0..SLOTS {
            reply(&ch, 0x33, 0x02, true);
        }
        reply(&ch, 0x33, 0x02, true);
        reply(&ch, 0x33, 0x01, false); // もう一度断られた
        assert!(run(&ch, &mut b).is_err());
        assert!(b.got.is_empty());
        assert!(!starts(&ch));
    }

    #[test]
    fn silence_never_streams() {
        // どの段階で黙っても、流し始めの返事が無ければ 1 バイトも送らない。
        for answered in 0..20 {
            let ch = Channel::mock();
            let mut b = Rec::default();
            let mut n = 0;
            let mut r = |id, sub, ok| {
                if n < answered {
                    reply(&ch, id, sub, ok);
                }
                n += 1;
            };
            r(0x37, 0x03, false);
            for _ in 0..SLOTS {
                r(0x31, 0x04, false);
            }
            r(0x33, 0x02, true);
            r(0x33, 0x01, true);
            r(0x37, 0x01, true);
            assert!(run(&ch, &mut b).is_err());
            assert!(b.got.is_empty(), "answered {answered}");
        }
    }

    #[test]
    fn broken_transfer_is_closed() {
        let ch = Channel::mock();
        let mut b = Rec {
            fail: true,
            ..Default::default()
        };
        reply(&ch, 0x37, 0x03, false);
        empty_slots(&ch);
        reply(&ch, 0x33, 0x02, true);
        reply(&ch, 0x33, 0x01, true);
        reply(&ch, 0x37, 0x01, true);
        reply(&ch, 0x39, 0x01, true);
        assert!(run(&ch, &mut b).is_err());
        let sent = ch.mock_sent();
        assert_eq!(sent[sent.len() - 2], [0x36, 0x02]);
        assert_eq!(sent[sent.len() - 1], [0x38, 0x01, 0x02, 0]);
    }

    #[test]
    fn placement() {
        let s = |start, size| Some(Slot { start, size });
        assert_eq!(place(&[None, None], 100), Some((0, 0)));
        assert_eq!(place(&[s(0, 100), None], 100), Some((1, 100)));
        assert_eq!(place(&[s(100, 50), None, s(150, 10)], 100), Some((1, 0)));
        assert_eq!(place(&[s(50, 50), None, s(120, 10)], 60), Some((1, 130)));
        assert_eq!(place(&[s(0, 24000), None], 1601), None); // 空きが足りない
        assert_eq!(place(&[s(0, 1), s(1, 1)], 1), None); // 番号が足りない
    }

    #[test]
    fn lcd_settings() {
        let ch = Channel::mock();
        let mut r = [0u8; 64];
        (r[0], r[1], r[0x18], r[0x1A]) = (0x31, 0x01, 70, 2);
        ch.mock_reply(&r);
        assert_eq!(info(&ch).unwrap(), (70, 2));
        set_info(&ch, 55, 3).unwrap();
        assert_eq!(ch.mock_sent()[1], [0x30, 0x02, 0x01, 55, 0, 0, 1, 3]);
    }

    /// 左上だけ赤い 4×2 の画像 → 中央の 2×2 を使い、向きに合わせて回る。
    #[test]
    fn picture_is_cropped_and_rotated() {
        let mut img = RgbaImage::from_pixel(4, 2, Rgba([0, 0, 255, 255]));
        img.put_pixel(1, 0, Rgba([255, 0, 0, 255]));
        img.put_pixel(0, 0, Rgba([0, 255, 0, 255])); // 切り落とされる
        let at = |o: u8, x, y| *fit(&img, o, 2).get_pixel(x, y) == Rgba([255, 0, 0, 255]);
        assert!(at(0, 0, 0) && at(1, 1, 0) && at(2, 1, 1) && at(3, 0, 1));
        let p = prepare_static(&DynamicImage::ImageRgba8(img), 0);
        assert_eq!(p.data.len(), (SIDE * SIDE * 4) as usize);
        assert_eq!(p.data[3], 0);
        assert!(!p.animated());
    }

    fn gif(frames: u32, side: u32) -> Vec<u8> {
        let mut out = vec![];
        let mut e = GifEncoder::new(&mut out);
        for i in 0..frames {
            let img = RgbaImage::from_fn(side, side, |x, y| {
                let v = (x * 31 + y * 17 + i * 53) as u8;
                Rgba([v, v ^ 90, v.wrapping_mul(3), 255])
            });
            e.encode_frame(Frame::from_parts(
                img,
                0,
                0,
                Delay::from_numer_denom_ms(50, 1),
            ))
            .unwrap();
        }
        drop(e);
        out
    }
    fn length_ms(b: &[u8]) -> (usize, u32) {
        let f = gif_frames(b).unwrap().collect_frames().unwrap();
        let ms = f.iter().map(|f| f.delay().numer_denom_ms());
        (f.len(), ms.map(|(n, d)| n / d).sum())
    }

    #[test]
    fn animated_webp_becomes_a_gif() {
        // 16×16・3 コマ・各 120ms。
        let src = include_bytes!("../testdata/anim.webp");
        assert!(moves(src).unwrap());
        let p = prepare_gif(src, 0, 32, 1 << 20).unwrap();
        assert!(p.data.starts_with(b"GIF89a"));
        assert_eq!(length_ms(&p.data), (3, 360));
    }

    #[test]
    fn gif_keeps_its_timing_even_when_thinned() {
        let src = gif(12, 32);
        let p = prepare_gif(&src, 0, 32, 1 << 20).unwrap();
        assert!(p.animated());
        assert_eq!((p.step, length_ms(&p.data)), (1, (12, 600)));
        let half = prepare_gif(&src, 0, 32, p.data.len() * 6 / 10).unwrap();
        assert_eq!((half.step, length_ms(&half.data)), (2, (6, 600)));
        assert!(half.data.len() <= p.data.len() * 6 / 10);
        assert!(prepare_gif(&src, 0, 32, 500).is_err());
    }
}
