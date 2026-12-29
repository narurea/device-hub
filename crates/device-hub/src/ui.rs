//! 部品 (カード・行・トグル・スライダー・セグメント・ドロップダウン・ボタン…)。
//!
//! 部品はすべて `Shell` を相手にしたリスナーを作るので `cx: &mut Context<Shell>` を取る。
//! 見た目の約束は theme.rs の先頭: アクセント = オン / 実行、明るい板 = 選択中 (`pick`)。

use crate::app::{CbF, PopItem, Shell};
use crate::{motion, theme};
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::rc::Rc;

// ====================================================================== 文字

pub fn icon(name: &str, size: f32, color: Hsla) -> Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(size))
        .flex_none()
        .text_color(color)
}

pub fn title(text: impl Into<SharedString>) -> Div {
    let p = theme::pal();
    div()
        .text_size(px(theme::T_TITLE))
        .line_height(px(32.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.fg)
        .child(text.into())
}

pub fn section_label(text: &str) -> Div {
    let p = theme::pal();
    div()
        .text_size(px(theme::T_SMALL))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.sub)
        .child(text.to_string())
}

pub fn sub(text: impl Into<SharedString>) -> Div {
    let p = theme::pal();
    div()
        .text_size(px(theme::T_HEAD))
        .line_height(px(19.))
        .text_color(p.sub)
        .child(text.into())
}

pub fn faint(text: impl Into<SharedString>) -> Div {
    let p = theme::pal();
    div()
        .text_size(px(theme::T_SMALL))
        .line_height(px(17.))
        .text_color(p.faint)
        .child(text.into())
}

/// 大きな数字 (DPI など)。
pub fn big_number(text: impl Into<SharedString>, size: f32) -> Div {
    let p = theme::pal();
    div()
        .font(theme::display_font())
        .text_size(px(size))
        .line_height(px(size * 1.05))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.fg)
        .child(text.into())
}

// ====================================================================== 面

/// 単独のカード (見出し無し)。子を足して使う。
pub fn card() -> Div {
    div()
        .relative()
        .rounded(px(theme::R_CARD))
        .bg(theme::pal().card)
}

/// 見出し + グループ。見出しは面の外に小さく置き、`body` (塗りのある面) に行を足す。
pub fn card_titled(title: &str, icon_name: &str, trailing: Option<AnyElement>) -> Div {
    let p = theme::pal();
    div().relative().flex().flex_col().gap(px(6.)).child(
        div()
            .relative()
            .flex()
            .items_center()
            .gap(px(8.))
            .min_h(px(30.))
            .px(px(4.))
            .child(icon(icon_name, 15., p.sub))
            .child(
                div()
                    .flex_1()
                    .text_size(px(theme::T_HEAD))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.fg)
                    .child(title.to_string()),
            )
            .when_some(trailing, |d, t| d.child(t)),
    )
}

/// 見出しの下の面 (左右の余白つき)。
pub fn body() -> Div {
    card().flex().flex_col().px(px(16.)).py(px(4.))
}

/// 設定の 1 行。
pub fn row(label: &str, help: Option<&str>, control: impl IntoElement) -> Div {
    row_with(label, help.map(|h| faint(h.to_string())), control)
}

/// 説明の部分を自前で作る行。
pub fn row_with(label: &str, help: Option<Div>, control: impl IntoElement) -> Div {
    let p = theme::pal();
    // 窓が狭いときは、文字をつぶさずに操作部を次の行へ送る。
    let label_w = if help.is_some() { 170. } else { 90. };
    div()
        .relative()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(16.))
        .gap_y(px(6.))
        .min_h(px(46.))
        .py(px(7.))
        .border_t_1()
        .border_color(p.hair)
        .child(
            div()
                .flex_1()
                .min_w(px(label_w))
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(
                    div()
                        .text_size(px(theme::T_BODY))
                        .text_color(p.fg)
                        .child(label.to_string()),
                )
                .children(help),
        )
        .child(
            div()
                .flex_none()
                .ml_auto()
                .flex()
                .items_center()
                .child(control),
        )
}

/// 区切りの無い行 (カードの先頭用)。
pub fn row_first(label: &str, help: Option<&str>, control: impl IntoElement) -> Div {
    row(label, help, control).border_t_0()
}

pub fn chip(text: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .px(px(8.))
        .h(px(20.))
        .flex()
        .items_center()
        .rounded(px(10.))
        .bg(theme::alpha(color, 0.15))
        .text_size(px(theme::T_SMALL))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color)
        .child(text.into())
}

pub fn sync_dot(pending: bool) -> Div {
    let p = theme::pal();
    div()
        .size(px(7.))
        .rounded(px(3.5))
        .bg(if pending { p.warn } else { p.ok })
}

/// いくつかから 1 つ選ぶ項目の見た目。選択中は明るい板 (アクセントは「オン」専用)。
pub fn pick(d: Stateful<Div>, on: bool, cx: &Context<Shell>) -> Stateful<Div> {
    let p = theme::pal();
    let d = if on {
        d.bg(p.raised)
            .text_color(p.fg)
            .font_weight(FontWeight::SEMIBOLD)
            .shadow(lift())
    } else {
        d.bg(p.ctrl).text_color(p.sub).hover(|s| s.bg(p.ctrl_hover))
    };
    keyable(d, cx)
}

thread_local! {
    static BEHIND_MODAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// いま組み立てているのがダイアログの後ろの画面か (`Shell::render` が立てる)。
pub fn set_behind_modal(on: bool) {
    BEHIND_MODAL.with(|b| b.set(on));
}

/// Tab で移動し Enter / Space で押せるようにする。枠が出るのはキーボードで動かしたときだけ。
///
/// マウスで押したときはフォーカスを `Shell` に戻す — キー入力テストやショートカットが
/// 「本文にフォーカスがある」ことを前提にしているため。
pub fn keyable(d: Stateful<Div>, cx: &Context<Shell>) -> Stateful<Div> {
    if BEHIND_MODAL.with(|b| b.get()) {
        return d;
    }
    d.tab_index(0)
        .focus_visible(|s| {
            s.shadow(vec![BoxShadow {
                color: theme::pal().accent,
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(2.),
                inset: true,
            }])
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, w, cx| {
                w.focus(&this.focus, cx);
                w.prevent_default();
            }),
        )
}

/// 選択中の板の、ごく浅い影。
fn lift() -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: theme::hex(0x000000, if theme::is_light() { 0.16 } else { 0.25 }),
        offset: point(px(0.), px(1.)),
        blur_radius: px(3.),
        spread_radius: px(0.),
        inset: false,
    }]
}

/// デバイスの種類を表すアイコン名。
pub fn device_icon(d: &devhub_core::DeviceInfo) -> &'static str {
    use devhub_core::{DeviceKind, DriverKind};
    match d.kind {
        DeviceKind::Mouse => "mouse",
        DeviceKind::Keyboard => "keyboard",
        DeviceKind::Cooler => "fan",
        DeviceKind::Other if d.driver == DriverKind::Walkplay => "headphones",
        DeviceKind::Other => "usb",
    }
}

/// 代表の測定値 (サイドバー・ホーム)。
pub fn reading_pill(text: String) -> Div {
    let p = theme::pal();
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .text_size(px(theme::T_SMALL))
        .text_color(p.sub)
        .child(icon("thermometer", 14., p.fg))
        .child(text)
}

pub fn battery_pill(pct: u8, charging: bool) -> Div {
    let p = theme::pal();
    // 4 段階の残量アイコン。充電中は稲妻、20% 以下は橙、10% 以下は赤。
    let (ic, c) = if charging {
        ("battery-charging", p.ok)
    } else if pct <= 10 {
        ("battery-warning", p.danger)
    } else if pct <= 20 {
        ("battery", p.warn)
    } else if pct > 75 {
        ("battery-full", p.fg)
    } else if pct > 50 {
        ("battery-medium", p.fg)
    } else {
        ("battery-low", p.fg)
    };
    div()
        .flex()
        .items_center()
        .gap(px(4.))
        .text_size(px(theme::T_SMALL))
        .text_color(if charging { p.ok } else { p.sub })
        .child(icon(ic, 14., c))
        .child(if charging {
            "充電中".to_string()
        } else {
            format!("{pct}%")
        })
}

pub fn swatch(c: Hsla, size: f32, selected: bool) -> Div {
    let p = theme::pal();
    div()
        .size(px(size))
        .rounded(px(size / 2.))
        .bg(c)
        .border_2()
        .border_color(if selected {
            p.fg
        } else {
            theme::alpha(p.fg, 0.12)
        })
}

pub fn empty_state(icon_name: &str, title_text: &str, body_text: &str) -> Div {
    let p = theme::pal();
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(10.))
        .py(px(40.))
        .child(
            div()
                .size(px(56.))
                .rounded(px(theme::R_CARD))
                .flex()
                .items_center()
                .justify_center()
                .bg(p.ctrl)
                .child(icon(icon_name, 26., p.sub)),
        )
        .child(
            div()
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title_text.to_string()),
        )
        .child(
            div()
                .max_w(px(420.))
                .text_center()
                .text_size(px(theme::T_HEAD))
                .text_color(p.sub)
                .child(body_text.to_string()),
        )
}

// ====================================================================== ボタン

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Btn {
    Primary,
    Glass,
    Ghost,
    Danger,
}

pub fn button(
    id: impl Into<SharedString>,
    label: &str,
    icon_name: Option<&str>,
    style: Btn,
    cx: &mut Context<Shell>,
    on: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) -> Stateful<Div> {
    let p = theme::pal();
    let id: SharedString = id.into();
    let (fg, bg, hot) = match style {
        Btn::Primary => (p.on_accent, p.accent, theme::alpha(p.accent, 0.88)),
        Btn::Danger => (
            p.danger,
            theme::alpha(p.danger, 0.12),
            theme::alpha(p.danger, 0.2),
        ),
        Btn::Glass => (p.fg, p.ctrl, p.ctrl_hover),
        Btn::Ghost => (p.sub, theme::alpha(p.ctrl, 0.), p.ctrl),
    };
    let d = keyable(div().id(id), cx)
        .relative()
        .h(px(32.))
        .px(px(13.))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(7.))
        .rounded(px(theme::R_CTRL))
        .cursor_pointer()
        .text_size(px(theme::T_HEAD))
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .text_color(fg)
        .bg(bg)
        .hover(move |s| s.bg(hot))
        .active(|s| s.opacity(0.75));
    d.when_some(icon_name, |d, n| {
        d.child(div().relative().child(icon(n, 15., fg)))
    })
    .when(!label.is_empty(), |d| {
        d.child(div().relative().child(label.to_string()))
    })
    .on_click(cx.listener(move |this, _, w, cx| on(this, w, cx)))
}

/// アイコンだけのボタン。
pub fn icon_button(
    id: impl Into<SharedString>,
    icon_name: &str,
    cx: &mut Context<Shell>,
    on: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) -> Stateful<Div> {
    let p = theme::pal();
    keyable(div().id(id.into()), cx)
        .size(px(32.))
        .rounded(px(theme::R_CTRL))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.bg(p.ctrl_hover))
        .child(icon(icon_name, 15., p.sub))
        .on_click(cx.listener(move |this, _, w, cx| on(this, w, cx)))
}

// ====================================================================== トグル

/// スイッチ (Windows 11 と同じ形)。オフは輪郭だけ、オンはアクセントで塗る。
pub fn toggle(
    id: impl Into<SharedString>,
    on: bool,
    cx: &mut Context<Shell>,
    f: impl Fn(&mut Shell, bool, &mut Context<Shell>) + 'static,
) -> Stateful<Div> {
    let p = theme::pal();
    let id: SharedString = id.into();
    let k = motion::ease(&format!("tg:{id}"), on);
    let pressed_key = format!("tgp:{id}");
    // 乗せると少し膨らみ、押すと横に伸びる。
    let hov = motion::hovered(&pressed_key);
    let grow = motion::ease(&format!("tgh:{id}"), hov);
    let squash = motion::ease(&format!("tgs:{id}"), hov && motion::is_down());
    let (w, h) = (42., 22.);
    let dia = 12. + grow * 2.;
    let knob = dia + squash * 4.;
    let edge = (h - dia) / 2.;
    let x = edge + k * (w - edge * 2. - knob);
    keyable(div().id(id), cx)
        .relative()
        .w(px(w))
        .h(px(h))
        .flex_none()
        .rounded(px(h / 2.))
        .bg(theme::mix(p.ctrl, p.accent, k))
        .cursor_pointer()
        .child(motion::track(pressed_key))
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(px(h / 2.))
                .border_1()
                .border_color(theme::mix(p.faint, p.accent, k)),
        )
        .child(
            div()
                .absolute()
                .top(px(edge))
                .left(px(x))
                .w(px(knob))
                .h(px(dia))
                .rounded(px(dia / 2.))
                .bg(theme::mix(p.sub, p.on_accent, k)),
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            f(this, !on, cx);
            cx.stop_propagation();
            cx.notify();
        }))
}

// ====================================================================== スライダー

/// 値を step に丸める。
pub fn quantize(v: f32, min: f32, max: f32, step: f32) -> f32 {
    let v = if step > 0. {
        min + ((v - min) / step).round() * step
    } else {
        v
    };
    v.clamp(min, max)
}

pub fn slider(
    id: &str,
    value: f32,
    min: f32,
    max: f32,
    step: f32,
    color: Option<Hsla>,
    cx: &mut Context<Shell>,
    f: impl Fn(&mut Shell, f32, &mut Context<Shell>) + 'static,
) -> Stateful<Div> {
    slider_curve(id, value, min, max, step, 1., color, cx, f)
}

/// `gamma` > 1 で低い値ほど細かく動かせる (DPI など桁が広い値)。
pub fn slider_curve(
    id: &str,
    value: f32,
    min: f32,
    max: f32,
    step: f32,
    gamma: f32,
    color: Option<Hsla>,
    cx: &mut Context<Shell>,
    f: impl Fn(&mut Shell, f32, &mut Context<Shell>) + 'static,
) -> Stateful<Div> {
    let p = theme::pal();
    let rect_key = format!("sl:{id}");
    let dragging = motion::is_down() && motion::hovered(&format!("slh:{id}"));
    let t = if max > min {
        ((value - min) / (max - min)).clamp(0., 1.).powf(1. / gamma)
    } else {
        0.
    };
    let ts = motion::spring_with(&format!("slv:{id}"), t, 30.);
    let grow = motion::ease(&format!("slg:{id}"), dragging);
    let accent = color.unwrap_or(p.accent);
    let f = Rc::new(f);
    let apply: CbF = Rc::new(move |this: &mut Shell, t: f32, cx: &mut Context<Shell>| {
        let v = quantize(min + t.powf(gamma) * (max - min), min, max, step);
        f(this, v, cx);
    });
    let rk = rect_key.clone();
    // 太いピル。塗りの右端に細い取っ手があり、つかむ場所が分かる。
    let (h, r) = (20., 10.);
    div()
        .id(SharedString::from(format!("slider-{id}")))
        .relative()
        .h(px(30.))
        .flex_1()
        .min_w(px(110.))
        .cursor_pointer()
        .child(motion::track(format!("slh:{id}")))
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(5.))
                .h(px(h))
                .rounded(px(r))
                .bg(p.track)
                .child(
                    // 値 0..1 が対応する範囲 (両端の丸みを除く)。ドラッグもこの矩形で測る。
                    div()
                        .absolute()
                        .left(px(r))
                        .right(px(r))
                        .top_0()
                        .h_full()
                        .child(motion::track(rect_key))
                        .child(
                            // 左右に丸みぶんはみ出させ、取っ手の右側まで 1 枚で塗る。
                            div()
                                .absolute()
                                .left_0()
                                .top_0()
                                .h_full()
                                .w(relative(ts))
                                .child(
                                    div()
                                        .absolute()
                                        .left(px(-r))
                                        .right(px(-r))
                                        .top_0()
                                        .h_full()
                                        .rounded(px(r))
                                        .bg(accent),
                                ),
                        )
                        .child(
                            div()
                                .absolute()
                                .left(relative(ts))
                                .ml(px(-1.5))
                                .top(px(5. - grow * 2.))
                                .w(px(3.))
                                .h(px(h - 10. + grow * 4.))
                                .rounded(px(1.5))
                                .bg(theme::ink_on(accent)),
                        ),
                ),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                motion::set_down(true);
                this.begin_drag(&rk, false, apply.clone(), e.position, cx);
            }),
        )
}

/// スライダー + 値表示の 1 行分の部品。
pub fn slider_value(
    id: &str,
    value: f32,
    min: f32,
    max: f32,
    step: f32,
    unit: &str,
    cx: &mut Context<Shell>,
    f: impl Fn(&mut Shell, f32, &mut Context<Shell>) + 'static,
) -> Div {
    let p = theme::pal();
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .w(px(270.))
        .child(slider(id, value, min, max, step, None, cx, f))
        .child(
            div()
                .w(px(62.))
                .flex()
                .justify_end()
                .text_size(px(theme::T_HEAD))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.fg)
                .child(fmt_num(value, step, unit)),
        )
}

/// `slider_value` + 右側に直接入力できる数値欄。`input` は `Shell::num_field` で用意する
/// (入力欄は単位つき表示文字列を持つので `unit` は `num_field` 側で渡す)。
pub fn slider_value_edit(
    id: &str,
    value: f32,
    min: f32,
    max: f32,
    step: f32,
    input: &Entity<InputState>,
    cx: &mut Context<Shell>,
    f: impl Fn(&mut Shell, f32, &mut Context<Shell>) + 'static,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .w(px(280.))
        .child(slider(id, value, min, max, step, None, cx, f))
        .child(
            div()
                .w(px(84.))
                .child(gpui_kit::component::input::Input::new(input)),
        )
}

pub fn fmt_num(v: f32, step: f32, unit: &str) -> String {
    let dec = if step >= 1. {
        0
    } else if step >= 0.1 {
        1
    } else if step >= 0.01 {
        2
    } else {
        3
    };
    format!("{:.*}{}", dec, v, unit)
}

// ====================================================================== セグメント

/// 選択肢を 1 本に並べたときに文字が欠けない幅の見積もり (px)。`pad` は 1 つあたりの余白。
pub fn seg_width(labels: &[String], pad: f32) -> f32 {
    let w = |s: &String| {
        s.chars()
            .map(|c| if c.is_ascii() { 8. } else { 13. })
            .sum::<f32>()
    };
    let widest = labels.iter().map(w).fold(0., f32::max);
    labels.len() as f32 * (widest + pad) + 6.
}

pub fn segmented(
    id: &str,
    options: &[String],
    selected: usize,
    cx: &mut Context<Shell>,
    f: impl Fn(&mut Shell, usize, &mut Context<Shell>) + 'static,
) -> Div {
    let p = theme::pal();
    let n = options.len().max(1);
    let x = motion::spring_with(&format!("seg:{id}"), selected.min(n - 1) as f32, 22.);
    let f = Rc::new(f);
    let mut row = div()
        .relative()
        .flex()
        .flex_row()
        .p(px(3.))
        .min_w(px(seg_width(options, 20.)))
        .rounded(px(theme::R_CTRL))
        .bg(p.ctrl);
    // 動く選択面。
    row = row.when(selected < n, |row| {
        row.child(
            div()
                .absolute()
                .top(px(3.))
                .bottom(px(3.))
                .left(px(3.))
                .right(px(3.))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(relative(x / n as f32))
                        .w(relative(1. / n as f32))
                        .rounded(px(theme::R_IN))
                        .bg(p.raised)
                        .shadow(lift()),
                ),
        )
    });
    for (i, o) in options.iter().enumerate() {
        let f = f.clone();
        let on = i == selected;
        row = row.child(
            keyable(div().id(SharedString::from(format!("seg-{id}-{i}"))), cx)
                .rounded(px(theme::R_IN))
                .relative()
                .flex_1()
                .h(px(28.))
                .px(px(10.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .text_size(px(theme::T_HEAD))
                .font_weight(if on {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if on { p.fg } else { p.sub })
                .whitespace_nowrap()
                .child(o.clone())
                .on_click(cx.listener(move |this, _, _, cx| {
                    f(this, i, cx);
                    cx.notify();
                })),
        );
    }
    row
}

// ====================================================================== ドロップダウン

pub fn select(
    id: &str,
    items: Vec<PopItem>,
    current: &str,
    width: f32,
    cx: &mut Context<Shell>,
    f: impl Fn(&mut Shell, usize, &mut Window, &mut Context<Shell>) + 'static,
) -> Stateful<Div> {
    let p = theme::pal();
    let anchor = format!("sel:{id}");
    let a2 = anchor.clone();
    let f = Rc::new(f);
    keyable(div().id(SharedString::from(format!("select-{id}"))), cx)
        .relative()
        .h(px(32.))
        .w(px(width))
        .px(px(12.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(theme::R_CTRL))
        .cursor_pointer()
        .child(motion::track(anchor))
        .bg(p.ctrl)
        .hover(|s| s.bg(p.ctrl_hover))
        .child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .text_size(px(theme::T_HEAD))
                .text_color(p.fg)
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(current.to_string()),
        )
        .child(div().relative().child(icon("chevrons-up-down", 13., p.sub)))
        .on_click(cx.listener(move |this, _, w, cx| {
            let f = f.clone();
            this.open_popup(
                &a2,
                items.clone(),
                width,
                Rc::new(move |s, i, w, cx| f(s, i, w, cx)),
                w,
                cx,
            );
        }))
}

// ====================================================================== ステッパー

pub fn stepper(
    id: &str,
    value: i64,
    min: i64,
    max: i64,
    unit: &str,
    cx: &mut Context<Shell>,
    f: impl Fn(&mut Shell, i64, &mut Context<Shell>) + 'static,
) -> Div {
    let p = theme::pal();
    let f = Rc::new(f);
    let f2 = f.clone();
    let btn = |sid: String, ic: &str, enabled: bool| {
        keyable(div().id(SharedString::from(sid)), cx)
            .size(px(28.))
            .rounded(px(theme::R_IN))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .when(enabled, |d| d.hover(|s| s.bg(p.ctrl_hover)))
            .child(icon(ic, 14., if enabled { p.fg } else { p.faint }))
    };
    div()
        .flex()
        .items_center()
        .gap(px(2.))
        .p(px(2.))
        .rounded(px(theme::R_CTRL))
        .bg(p.ctrl)
        .child(
            btn(format!("st-{id}-m"), "minus", value > min).on_click(cx.listener(
                move |this, _, _, cx| {
                    if value > min {
                        f(this, value - 1, cx);
                        cx.notify();
                    }
                },
            )),
        )
        .child(
            div()
                .min_w(px(48.))
                .flex()
                .justify_center()
                .text_size(px(theme::T_HEAD))
                .font_weight(FontWeight::SEMIBOLD)
                .child(format!("{value}{unit}")),
        )
        .child(
            btn(format!("st-{id}-p"), "plus", value < max).on_click(cx.listener(
                move |this, _, _, cx| {
                    if value < max {
                        f2(this, value + 1, cx);
                        cx.notify();
                    }
                },
            )),
        )
}

/// 表示を自由にできるステッパー。
pub fn stepper_custom(
    id: &str,
    text: String,
    can_dec: bool,
    can_inc: bool,
    cx: &mut Context<Shell>,
    dec: impl Fn(&mut Shell, &mut Context<Shell>) + 'static,
    inc: impl Fn(&mut Shell, &mut Context<Shell>) + 'static,
) -> Div {
    let p = theme::pal();
    let btn = |sid: String, ic: &str, enabled: bool| {
        keyable(div().id(SharedString::from(sid)), cx)
            .size(px(28.))
            .rounded(px(theme::R_IN))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .when(enabled, |d| d.hover(|s| s.bg(p.ctrl_hover)))
            .child(icon(ic, 13., if enabled { p.fg } else { p.faint }))
    };
    div()
        .flex()
        .items_center()
        .gap(px(2.))
        .p(px(2.))
        .rounded(px(theme::R_CTRL))
        .bg(p.ctrl)
        .child(
            btn(format!("sc-{id}-m"), "minus", can_dec).on_click(cx.listener(
                move |this, _, _, cx| {
                    if can_dec {
                        dec(this, cx);
                        cx.notify();
                    }
                },
            )),
        )
        .child(
            div()
                .min_w(px(58.))
                .flex()
                .justify_center()
                .text_size(px(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text),
        )
        .child(
            btn(format!("sc-{id}-p"), "plus", can_inc).on_click(cx.listener(
                move |this, _, _, cx| {
                    if can_inc {
                        inc(this, cx);
                        cx.notify();
                    }
                },
            )),
        )
}

// ====================================================================== タブバー

pub fn tab_bar(
    id: &str,
    tabs: &[(String, &'static str)],
    selected: usize,
    cx: &mut Context<Shell>,
    f: impl Fn(&mut Shell, usize, &mut Context<Shell>) + 'static,
) -> Div {
    let p = theme::pal();
    let f = Rc::new(f);
    // 各タブの位置を記録し、選択面をばねで動かす。
    let cont = format!("tabs:{id}");
    // 狭い窓でタブが多いときは詰めて、右端まで見えるようにする。
    let tight = tabs.len() > 6 && motion::rect("root-size").is_some_and(|r| r[2] < 1200.);
    let (pad, gap) = if tight { (8., 5.) } else { (14., 7.) };
    let sel_rect = motion::rect(&format!("tab:{id}:{selected}"));
    let base = motion::rect(&cont);
    let (tx, tw) = match (sel_rect, base) {
        (Some(r), Some(b)) => (r[0] - b[0], r[2]),
        _ => (0., 0.),
    };
    let x = motion::spring_with(&format!("tabx:{id}"), tx, 20.);
    let w = motion::spring_with(&format!("tabw:{id}"), tw, 20.);
    let mut bar = div()
        .relative()
        .flex()
        .flex_row()
        .p(px(3.))
        .rounded(px(theme::R_CTRL + 1.))
        .bg(p.ctrl)
        .child(motion::track(cont));
    if w > 1. {
        bar = bar.child(
            div()
                .absolute()
                .top(px(3.))
                .bottom(px(3.))
                .left(px(x))
                .w(px(w))
                .rounded(px(theme::R_IN + 1.))
                .bg(p.raised)
                .shadow(lift()),
        );
    }
    for (i, (label, ic)) in tabs.iter().enumerate() {
        let on = i == selected;
        let f = f.clone();
        bar = bar.child(
            keyable(div().id(SharedString::from(format!("tab-{id}-{i}"))), cx)
                .relative()
                .h(px(32.))
                .px(px(pad))
                .flex()
                .items_center()
                .gap(px(gap))
                .rounded(px(theme::R_IN + 1.))
                .cursor_pointer()
                .when(on && w <= 1., |d| d.bg(p.ctrl_hover))
                .when(!on, |d| d.hover(|s| s.bg(p.ctrl)))
                .child(motion::track(format!("tab:{id}:{i}")))
                .child(icon(ic, 15., if on { p.fg } else { p.sub }))
                .child(
                    div()
                        .text_size(px(theme::T_HEAD))
                        .font_weight(if on {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if on { p.fg } else { p.sub })
                        .whitespace_nowrap()
                        .child(label.clone()),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    f(this, i, cx);
                    cx.notify();
                })),
        );
    }
    bar
}

/// 横に並ぶカードのグリッド (幅に応じて 1〜2 列)。
pub fn grid2(children: Vec<AnyElement>) -> Div {
    let mut left = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(theme::GAP));
    let mut right = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(theme::GAP));
    for (i, c) in children.into_iter().enumerate() {
        if i % 2 == 0 {
            left = left.child(c);
        } else {
            right = right.child(c);
        }
    }
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap(px(theme::GAP))
        .child(left)
        .child(right)
}
