//! ホーム: 接続中のデバイスの一覧。

use crate::app::Shell;
use crate::ui::{self, Btn};
use crate::{motion, theme};
use devhub_core::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::sync::Arc;

impl Shell {
    pub fn page_home(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::pal();
        let mut devices = self.hub.devices.clone();
        devices.sort_by_key(|d| (!d.supported, d.kind != DeviceKind::Mouse, d.name.clone()));
        let n = devices.len();

        let mut grid = div().grid().grid_cols(3).gap(px(12.));
        for d in devices {
            grid = grid.child(self.device_tile(&d, cx));
        }

        let hero = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(ui::title("デバイス"))
            .child(ui::sub(if n == 0 {
                if self.hub.scanned {
                    "対応デバイスが見つかりません。USB / レシーバーを接続してください。".to_string()
                } else {
                    "デバイスを探しています…".to_string()
                }
            } else {
                format!("{n} 台を検出しました。ブラウザを閉じたまま設定できます。")
            }));

        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(theme::PAGE_GAP))
            .w_full()
            .max_w(px(theme::PAGE_MAX))
            .mx_auto()
            .p(px(theme::PAGE_PAD))
            .pt(px(theme::PAGE_TOP))
            .pb(px(theme::PAGE_BOT))
            .child(hero);
        if n == 0 && self.hub.scanned {
            col = col.child(
                ui::card().child(
                    div()
                        .relative()
                        .p(px(20.))
                        .child(ui::empty_state(
                            "usb",
                            "デバイスが接続されていません",
                            "Web 版 (mouse.fit / hub.xsyd.top) をブラウザで開いていると HID を掴まれて設定できないことがあります。ブラウザのタブを閉じてから再接続してください。",
                        ))
                        .child(
                            div()
                                .flex()
                                .justify_center()
                                .gap(px(8.))
                                .child(ui::button("rescan", "再検索", Some("refresh-cw"), Btn::Glass, cx, |this, _, cx| {
                                    this.hub.scan();
                                    cx.notify();
                                }))
                                .child(ui::button("demo", "デモで試す", Some("sparkles"), Btn::Primary, cx, |this, _, cx| {
                                    this.hub.switch_backend(Arc::new(devhub_core::demo::DemoHub::new()));
                                    cx.notify();
                                })),
                        ),
                ),
            );
        } else {
            col = col.child(grid);
        }
        col = col.child(self.home_tips());
        div()
            .id("home-scroll")
            .size_full()
            .overflow_y_scroll()
            .child(col)
            .text_color(p.fg)
    }

    fn device_tile(&mut self, d: &DeviceInfo, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::pal();
        let id = d.id.clone();
        let key = format!("tile:{}", d.id);
        let hover = motion::ease(&format!("tileh:{}", d.id), motion::hovered(&key));
        let name = self
            .prefs
            .nicknames
            .get(&d.id.0)
            .cloned()
            .unwrap_or_else(|| d.name.clone());
        let icon = match d.kind {
            DeviceKind::Mouse => "mouse",
            DeviceKind::Keyboard => "keyboard",
            DeviceKind::Other if d.driver == DriverKind::Walkplay => "headphones",
            DeviceKind::Other => "usb",
        };
        let status: (String, Hsla) = if !d.supported {
            ("検出済み · ドライバ未実装".into(), p.warn)
        } else if d.asleep {
            ("スリープ中 — 動かすと起動します".into(), p.warn)
        } else {
            (
                match d.transport {
                    Transport::Wired => "有線で接続中",
                    Transport::Wireless24G => "2.4GHz で接続中",
                    Transport::Bluetooth => "Bluetooth で接続中",
                    Transport::Unknown => "接続中",
                }
                .into(),
                p.ok,
            )
        };
        ui::keyable(div().id(SharedString::from(key.clone())), cx)
            .relative()
            .h(px(150.))
            .rounded(px(theme::R_CARD))
            .bg(theme::mix(p.card, p.ctrl_hover, hover * 0.6))
            .cursor_pointer()
            .child(motion::track(key))
            .child(
                div()
                    .relative()
                    .size_full()
                    .p(px(18.))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .child(
                                div()
                                    .size(px(40.))
                                    .rounded(px(theme::R_CTRL))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .bg(if d.supported {
                                        p.ctrl
                                    } else {
                                        theme::alpha(p.warn, 0.18)
                                    })
                                    .child(ui::icon(
                                        icon,
                                        21.,
                                        if d.supported { p.fg } else { p.warn },
                                    )),
                            )
                            .child(div().flex_1())
                            .when_some(
                                d.battery.and_then(|b| b.percent.map(|x| (x, b.charging))),
                                |dv, (x, c)| {
                                    dv.child(if d.asleep && !c {
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.))
                                            .text_size(px(theme::T_SMALL))
                                            .text_color(p.faint)
                                            .child(ui::icon("battery", 14., p.faint))
                                            .child(format!("{x}% · スリープ中"))
                                    } else {
                                        ui::battery_pill(x, c)
                                    })
                                },
                            ),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .pt(px(3.))
                            .child(div().size(px(6.)).rounded(px(3.)).bg(status.1))
                            .child(ui::faint(status.0)),
                    )
                    .child(
                        ui::faint(format!("{} · {:04X}:{:04X}", d.vendor, d.vid, d.pid)).pt(px(2.)),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_device(id.clone());
                cx.notify();
            }))
    }

    fn home_tips(&self) -> impl IntoElement {
        let p = theme::pal();
        let tip = |icon: &str, t: &str, b: &str| {
            div()
                .flex()
                .gap(px(12.))
                .child(
                    div()
                        .size(px(32.))
                        .flex_none()
                        .rounded(px(theme::R_CTRL))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(p.ctrl)
                        .child(ui::icon(icon, 15., p.sub)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(px(theme::T_HEAD))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(t.to_string()),
                        )
                        .child(ui::faint(b.to_string())),
                )
        };
        ui::card_titled("ヒント", "info", None).child(
            ui::body().gap(px(14.)).pt(px(14.)).pb(px(14.)).child(tip(
                "zap",
                "変更はすぐにデバイスへ書き込まれます",
                "Web 版と同じ即時反映です。右上の点が黄色の間は書き込み中、緑になれば完了です。",
            ))
            .child(tip(
                "feather",
                "ゲーム中も軽い",
                "アニメーションが止まると描画も止まります。背面にあるときは CPU / GPU をほぼ使いません。",
            ))
            .child(tip(
                "globe",
                "Web 版と同時に使わない",
                "ブラウザの configurator が開いていると HID を取り合います。どちらか一方を使ってください。",
            )),
        )
    }
}
