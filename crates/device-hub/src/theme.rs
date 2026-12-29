//! デザイントークン。
//!
//! 見た目の約束 (docs/FRONTEND.md「デザイン」):
//! - 窓全体が 1 枚の静かなパネル。壁紙はサイドバーにだけはっきり透ける。
//! - **アクセント色 = オン / 実行**、**明るい板 (`raised`) = 選択中**。飾りには使わない。
//! - 文字はどの面でもコントラスト 4.5:1 以上 (下のテストで確認)。
//!
//! 色はすべてここから取る。明暗・アクセント・ガラスの有無はプロセス全体の
//! 設定 (atomics) で、`pal()` が今の配色を返す。

use gpui_kit::*;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

static LIGHT: AtomicBool = AtomicBool::new(false);
static GLASS: AtomicBool = AtomicBool::new(true);
static MOTION: AtomicBool = AtomicBool::new(true);
static ACCENT: AtomicU8 = AtomicU8::new(0);

pub fn set_light(v: bool) {
    LIGHT.store(v, Ordering::Relaxed);
}
pub fn is_light() -> bool {
    LIGHT.load(Ordering::Relaxed)
}
pub fn set_glass(v: bool) {
    GLASS.store(v, Ordering::Relaxed);
}
pub fn glass_on() -> bool {
    GLASS.load(Ordering::Relaxed)
}
pub fn set_motion(v: bool) {
    MOTION.store(v, Ordering::Relaxed);
}
pub fn motion_on() -> bool {
    MOTION.load(Ordering::Relaxed)
}
pub fn set_accent(i: u8) {
    ACCENT.store(i.min(ACCENTS.len() as u8 - 1), Ordering::Relaxed);
}
pub fn accent_index() -> u8 {
    ACCENT.load(Ordering::Relaxed)
}

/// アクセント候補 (名前, 色)。
pub const ACCENTS: &[(&str, u32)] = &[
    ("アイス", 0x4cb4ff),
    ("ミント", 0x34d6a8),
    ("ライラック", 0xa98bff),
    ("サンセット", 0xff8a5c),
    ("ローズ", 0xff5c8a),
    ("ゴールド", 0xf5c24c),
];

static FONT_SEL: AtomicU8 = AtomicU8::new(0);

/// フォント選択肢: (id, 表示名, 主ファミリ, 日本語フォールバック)。
/// "Geist"/"IBM Plex Sans JP"/"Zen Maru Gothic" は fonts/ に同梱して
/// `install_fonts` で登録する。残りはシステムフォント前提だが、
/// 未インストールでもフォールバックで日本語が豆腐にならない。
pub const FONT_OPTIONS: &[(&str, &str, &str, &[&str])] = &[
    (
        "windows",
        "Windows 標準 (Segoe UI + Yu Gothic UI)",
        "Segoe UI",
        &["Yu Gothic UI", "Meiryo UI", "IBM Plex Sans JP"],
    ),
    (
        "modern",
        "モダン (Geist + IBM Plex Sans JP)",
        "Geist",
        &["IBM Plex Sans JP", "Yu Gothic UI"],
    ),
    (
        "rounded",
        "ラウンド (Geist + Zen Maru Gothic)",
        "Geist",
        &["Zen Maru Gothic", "IBM Plex Sans JP", "Yu Gothic UI"],
    ),
    (
        "plexjp",
        "IBM Plex Sans JP",
        "IBM Plex Sans JP",
        &["Yu Gothic UI"],
    ),
    (
        "zenmaru",
        "Zen Maru Gothic",
        "Zen Maru Gothic",
        &["IBM Plex Sans JP", "Yu Gothic UI"],
    ),
    (
        "mplus",
        "M PLUS Rounded 1c",
        "M PLUS Rounded 1c",
        &["IBM Plex Sans JP", "Yu Gothic UI"],
    ),
    (
        "bizudp",
        "BIZ UDPGothic",
        "BIZ UDPGothic",
        &["IBM Plex Sans JP", "Yu Gothic UI"],
    ),
    ("yugothic", "Yu Gothic UI", "Yu Gothic UI", &[]),
    ("meiryo", "Meiryo UI", "Meiryo UI", &["Yu Gothic UI"]),
];

/// 選択中のフォント (prefs.font の index)。範囲外は 0 (Windows 標準)。
pub fn set_font_id(id: &str) {
    let i = FONT_OPTIONS.iter().position(|o| o.0 == id).unwrap_or(0);
    FONT_SEL.store(i as u8, Ordering::Relaxed);
}
pub fn font_index() -> usize {
    (FONT_SEL.load(Ordering::Relaxed) as usize).min(FONT_OPTIONS.len() - 1)
}
pub fn font_id() -> &'static str {
    FONT_OPTIONS[font_index()].0
}

fn opt_font(i: usize) -> Font {
    let (_, _, family, fallbacks) = &FONT_OPTIONS[i.min(FONT_OPTIONS.len() - 1)];
    let mut f = font(*family);
    if !fallbacks.is_empty() {
        f.fallbacks = Some(FontFallbacks::from_fonts(
            fallbacks.iter().map(|s| s.to_string()).collect(),
        ));
    }
    f
}

/// UI 本文フォント (選択中のもの)。
pub fn ui_font() -> Font {
    opt_font(font_index())
}

/// 見出し・大きな数字用。tnum (表形式数字) を有効化する。
pub fn display_font() -> Font {
    let mut f = ui_font();
    f.features = FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)]));
    f
}

/// Zen Maru を登録済みか (選択されるまで登録しない)。
static FONTS_ZEN: AtomicBool = AtomicBool::new(false);

/// 同梱フォントをテキストシステムへ登録。
/// Geist + IBM Plex Sans JP は常時 (ほぼ全選択肢の本文/フォールバック)。
/// Zen Maru Gothic (7.6MB) は rounded/zenmaru 選択時だけ登録する —
/// 使わないのに DirectWrite 側にも常駐させないため。
/// フォント選択の変更時にも呼ぶ (`set_font_id` の後)。
pub fn install_fonts(cx: &App) {
    use std::borrow::Cow;
    let mut raw: Vec<&'static [u8]> = Vec::new();
    if !FONTS_GEIST.swap(true, Ordering::Relaxed) {
        raw.extend([
            include_bytes!("../fonts/Geist.ttf").as_slice(),
            include_bytes!("../fonts/IBMPlexSansJP-Regular.ttf").as_slice(),
            include_bytes!("../fonts/IBMPlexSansJP-Bold.ttf").as_slice(),
        ]);
    }
    let need_zen = matches!(font_id(), "rounded" | "zenmaru");
    if need_zen && !FONTS_ZEN.swap(true, Ordering::Relaxed) {
        raw.extend([
            include_bytes!("../fonts/ZenMaruGothic-Regular.ttf").as_slice(),
            include_bytes!("../fonts/ZenMaruGothic-Bold.ttf").as_slice(),
        ]);
    }
    if raw.is_empty() {
        return;
    }
    let fonts: Vec<Cow<'static, [u8]>> = raw.into_iter().map(Cow::Borrowed).collect();
    if let Err(e) = cx.text_system().add_fonts(fonts) {
        eprintln!("[devhub] フォントの登録に失敗: {e}");
    }
}

/// Geist/IBM Plex を登録済みか。
static FONTS_GEIST: AtomicBool = AtomicBool::new(false);

/// 等幅 (生データ・コード表示用のシステムフォント)。
pub const FONT_MONO: &str = "Cascadia Mono";

pub const SIDEBAR_W: f32 = 236.;
/// 角の丸み。グループ・タイル / 操作部・行 / 操作部の中の板 の 3 段だけ。
pub const R_CARD: f32 = 14.;
pub const R_CTRL: f32 = 10.;
pub const R_IN: f32 = 7.;
/// 文字サイズ。これ以外を増やさない (キーキャップの中と大きな数字は例外)。
pub const T_SMALL: f32 = 12.;
pub const T_BODY: f32 = 13.5;
pub const T_HEAD: f32 = 13.;
pub const T_TITLE: f32 = 24.;
pub const GAP: f32 = 20.;
/// 本文の最大幅 (大きな窓で「左に名前・右に操作」が離れすぎないように)。
pub const PAGE_MAX: f32 = 1200.;
/// ページの左右余白。
pub const PAGE_PAD: f32 = 32.;
/// タイトルバー (窓ボタン) の高さ。本文はこの下で切れる。
pub const TITLE_H: f32 = 36.;
/// ページ上部の余白。
pub const PAGE_TOP: f32 = 8.;
/// ページ下部の余白。
pub const PAGE_BOT: f32 = 48.;
/// ページ内のセクション間隔。
pub const PAGE_GAP: f32 = 18.;

/// 16 進 RGB → Hsla (alpha 付き)。
pub fn hex(v: u32, a: f32) -> Hsla {
    let mut c: Hsla = rgb(v).into();
    c.a = a;
    c
}

pub fn rgb_of(c: devhub_core::Rgb) -> Hsla {
    rgb(c.to_hex()).into()
}

/// 配色。
#[derive(Clone, Copy)]
pub struct Pal {
    pub light: bool,
    /// 本文。
    pub fg: Hsla,
    /// 補助テキスト。
    pub sub: Hsla,
    /// さらに弱いテキスト (説明・単位)。
    pub faint: Hsla,
    /// オン・実行。明るいテーマでは白い文字が載る濃さまで落としてある。
    pub accent: Hsla,
    pub accent_soft: Hsla,
    /// アクセント上の文字。
    pub on_accent: Hsla,
    pub danger: Hsla,
    pub ok: Hsla,
    pub warn: Hsla,
    /// 窓のパネル (不透明)。アクセントの色相をわずかに帯びる。
    pub solid: Hsla,
    /// サイドバー / ポップアップ (壁紙の上に重ねる濃さ)。
    pub side: Hsla,
    pub sheet: Hsla,
    /// 設定のグループ・タイル。
    pub card: Hsla,
    /// 細い縁 (ポップアップ・サイドバーの境)。
    pub edge: Hsla,
    /// 操作部の面 (ボタン・欄・選択肢の溝)。
    pub ctrl: Hsla,
    pub ctrl_hover: Hsla,
    /// 選択中の板 (`ctrl` の溝の中で使う。`card` の上に直に置く行には `ctrl_hover`)。
    pub raised: Hsla,
    /// トラック (スライダー・進捗の空き)。
    pub track: Hsla,
    /// 区切り線。
    pub hair: Hsla,
    /// モーダルの背後。
    pub scrim: Hsla,
    /// 影。
    pub shadow: Hsla,
    /// キーキャップ。
    pub key: Hsla,
    pub key_edge: Hsla,
}

/// 今の配色。毎フレーム何百回も呼ばれるので、明暗かアクセントが変わったときだけ作り直す。
pub fn pal() -> Pal {
    thread_local! {
        static NOW: std::cell::Cell<Option<(u8, Pal)>> = const { std::cell::Cell::new(None) };
    }
    let (light, i) = (is_light(), accent_index());
    NOW.with(|c| match c.get() {
        Some((k, p)) if k == i && p.light == light => p,
        _ => {
            let p = make(light, ACCENTS[i as usize].1);
            c.set(Some((i, p)));
            p
        }
    })
}

fn make(light: bool, acc: u32) -> Pal {
    let raw = hex(acc, 1.);
    let tint = |s: f32, l: f32| hsla(raw.h, s, l, 1.);
    let white = |a: f32| hex(0xffffff, a);
    let black = |a: f32| hex(0x000000, a);
    if light {
        let solid = tint(0.20, 0.955);
        // 白い文字が読める濃さになるまで落とす。
        let mut accent = raw;
        while contrast(accent, white(1.)) < 4.6 && accent.l > 0.1 {
            accent.l -= 0.01;
        }
        Pal {
            light,
            fg: hex(0x16161a, 1.),
            sub: black(0.68),
            faint: black(0.60),
            accent,
            accent_soft: alpha(accent, 0.12),
            on_accent: white(1.),
            danger: hex(0xc42b1c, 1.),
            ok: hex(0x12803c, 1.),
            warn: hex(0x9a4a00, 1.),
            solid,
            side: alpha(solid, 0.68),
            sheet: alpha(tint(0.24, 0.975), 0.94),
            card: white(0.72),
            edge: black(0.10),
            ctrl: black(0.055),
            ctrl_hover: black(0.095),
            raised: white(1.),
            track: black(0.12),
            hair: black(0.075),
            scrim: hex(0x1b2235, 0.28),
            shadow: black(0.20),
            key: white(0.95),
            key_edge: black(0.13),
        }
    } else {
        let solid = tint(0.14, 0.085);
        Pal {
            light,
            fg: hex(0xf6f6f8, 1.),
            sub: white(0.74),
            faint: white(0.60),
            accent: raw,
            accent_soft: alpha(raw, 0.18),
            on_accent: hex(0x101014, 1.),
            danger: hex(0xff8a85, 1.),
            ok: hex(0x4ade80, 1.),
            warn: hex(0xfbbf24, 1.),
            solid,
            side: alpha(tint(0.18, 0.07), 0.74),
            sheet: alpha(tint(0.14, 0.12), 0.95),
            card: white(0.055),
            edge: white(0.12),
            ctrl: white(0.075),
            ctrl_hover: white(0.13),
            raised: white(0.19),
            track: white(0.14),
            hair: white(0.075),
            scrim: hex(0x02040a, 0.5),
            shadow: black(0.45),
            key: white(0.10),
            key_edge: white(0.10),
        }
    }
}

/// サイドバーの壁紙を、テーマの明るさへ寄せる下塗り (極端な壁紙でも文字を読めるようにする)。
pub fn side_wash(light: bool) -> Hsla {
    if light {
        hex(0xffffff, 0.45)
    } else {
        hex(0x000000, 0.45)
    }
}

/// `c` を不透明な `bg` に重ねた色。
pub fn over(c: Hsla, bg: Hsla) -> Hsla {
    let a = c.a;
    alpha(mix(alpha(bg, 1.), alpha(c, 1.), a), 1.)
}

/// WCAG のコントラスト比 (どちらも不透明として扱う)。
pub fn contrast(a: Hsla, b: Hsla) -> f32 {
    let lum = |c: Hsla| {
        let c: Rgba = c.into();
        let f = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
    };
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// 塗りの上に載せる文字色 (白か黒の読めるほう)。
pub fn ink_on(c: Hsla) -> Hsla {
    let (w, k) = (hex(0xffffff, 1.), hex(0x101014, 1.));
    if contrast(c, w) >= contrast(c, k) {
        w
    } else {
        k
    }
}

/// 2 色の線形補間。
pub fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let a: Rgba = a.into();
    let b: Rgba = b.into();
    let t = t.clamp(0., 1.);
    Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
    .into()
}

pub fn alpha(c: Hsla, a: f32) -> Hsla {
    Hsla { a, ..c }
}

#[cfg(test)]
mod tests {
    use super::{contrast, hex, make, over, side_wash, ACCENTS};

    /// どのアクセント・明暗でも、文字が実際に載る面の上で 4.5:1 を満たす。
    #[test]
    fn text_is_readable_everywhere() {
        for light in [true, false] {
            for (name, acc) in ACCENTS {
                let p = make(light, *acc);
                let card = over(p.card, p.solid);
                let field = over(p.ctrl, card);
                let raised = over(p.raised, field);
                for (what, c) in [("fg", p.fg), ("sub", p.sub), ("faint", p.faint)] {
                    for (on, bg) in [
                        ("panel", p.solid),
                        ("card", card),
                        ("field", field),
                        ("raised", raised),
                    ] {
                        // 選択中の板には本文色しか載せない。
                        if on == "raised" && what != "fg" {
                            continue;
                        }
                        let r = contrast(over(c, bg), bg);
                        assert!(r >= 4.5, "{name} light={light} {what}/{on}: {r:.2}");
                    }
                }
                for (what, c) in [("danger", p.danger), ("ok", p.ok), ("warn", p.warn)] {
                    let r = contrast(c, card);
                    assert!(r >= 4.5, "{name} light={light} {what}: {r:.2}");
                }
                let r = contrast(p.on_accent, p.accent);
                assert!(r >= 4.5, "{name} light={light} on_accent: {r:.2}");
                let r = contrast(p.accent, card);
                assert!(r >= 3., "{name} light={light} accent: {r:.2}");
            }
        }
    }

    /// 壁紙が真っ白 / 真っ黒でも、サイドバーの文字が読める。
    #[test]
    fn any_wallpaper_stays_readable() {
        for light in [true, false] {
            for (name, acc) in ACCENTS {
                let p = make(light, *acc);
                for wall in [0xffffff, 0x000000, 0x808080] {
                    let wall = hex(wall, 1.);
                    // サイドバーは壁紙の明るさをテーマ側へ寄せてから重ねる (glass::Kind::Side)。
                    let bg = over(p.side, over(side_wash(light), wall));
                    let r = contrast(over(p.sub, bg), bg);
                    assert!(r >= 4.5, "{name} light={light} side: {r:.2}");
                }
            }
        }
    }
}
