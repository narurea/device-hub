//! 面の描画。
//!
//! ガラス (GPU backdrop-filter = `Window::paint_backdrop`、vendor/gpui-pre に足したもの) を
//! 使うのは **窓の枠にあたる所だけ**: サイドバーと、上に重なるポップアップ・ダイアログ。
//! 設定が載る面は不透明に近い塗りにして、文字の読みやすさが壁紙に左右されないようにする
//! (ぼかしの回数も画面あたり 1〜2 回で済む)。
//!
//! 使い方: 親 div を `.relative()` にして、最初の子に `glass::surface(Kind, r)` を置く。
//! ガラスを切ると (設定 / `DEVHUB_FAST=1`) 不透明な面にフォールバックする。

use crate::theme::{self, pal};
use gpui_kit::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// サイドバー。壁紙をぼかして透かす。
    Side,
    /// ポップアップ・ダイアログ・トースト。
    Sheet,
}

/// ガラスの面 (親いっぱいに広がる絶対配置の canvas)。
pub fn surface(kind: Kind, radius: f32) -> impl IntoElement {
    canvas(
        |b, _, _| b,
        move |_, bounds, window, _| paint(kind, radius, bounds, window),
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

fn paint(kind: Kind, radius: f32, bounds: Bounds<Pixels>, window: &mut Window) {
    let p = pal();
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    if w < 1. || h < 1. {
        return;
    }
    let corners = Corners::all(px(radius.min(w / 2.).min(h / 2.)));
    let glass = theme::glass_on();
    if glass {
        window.paint_backdrop(
            bounds,
            corners,
            BackdropFilter {
                blur: if kind == Kind::Side { 40. } else { 30. },
                saturation: 1.5,
                ..Default::default()
            },
        );
    }
    let fill = |window: &mut Window, c: Hsla, border: f32| {
        window.paint_quad(PaintQuad {
            bounds,
            corner_radii: corners,
            background: c.into(),
            border_widths: Edges::all(px(border)),
            border_color: p.edge,
            border_style: BorderStyle::default(),
        })
    };
    match kind {
        Kind::Side if glass => {
            fill(window, theme::side_wash(p.light), 0.);
            fill(window, p.side, 0.);
        }
        Kind::Side => fill(window, theme::mix(p.solid, p.fg, 0.03), 0.),
        Kind::Sheet if glass => fill(window, p.sheet, 1.),
        Kind::Sheet => fill(window, theme::alpha(p.sheet, 1.), 1.),
    }
}
