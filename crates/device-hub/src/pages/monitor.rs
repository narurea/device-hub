//! 状態タブ: `Capabilities::sensors` の今の値 (水温・回転数など) と、`section::COOLING` の設定。
//! 液晶タブ: `section::DISPLAY` の設定と操作。

use crate::app::{Shell, Tab};
use crate::{lcdlib, theme, ui};
use devhub_core::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::path::PathBuf;
use std::rc::Rc;

fn icon_of(kind: SensorKind) -> &'static str {
    match kind {
        SensorKind::Temperature => "thermometer",
        SensorKind::Speed | SensorKind::Duty => "gauge",
    }
}

const COOLING_NOTE: &str = "「静音」「標準」「高性能」は水温に合わせて変わります。\
    どの設定でも、水温が 45°C を超えると出力を上げ、55°C 以上は 100% にします。\
    「そのまま」を選ぶとアプリからは送りません (前に選んだ設定は本体に残ります)。\
    NZXT CAM が動いていると、互いに上書きします。";

impl Shell {
    /// 左: 画像を選ぶ・履歴 / 右: 丸いプレビューと明るさ・向き。
    pub fn page_display(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(s) = self.cur() else { return div() };
        let (Some(caps), Some(state)) = (s.caps.clone(), s.state.clone()) else {
            return div();
        };
        let mine = |sec: &str| sec == section::DISPLAY;

        let mut set = ui::body().child(self.display_preview(cx.has_active_drag()));
        for sp in caps.settings.iter().filter(|x| mine(&x.section)) {
            set = set.child(self.setting_row(sp, state.settings.get(&sp.id), false, window, cx));
        }
        let mut act = ui::body();
        for (i, a) in caps.actions.iter().filter(|x| mine(&x.section)).enumerate() {
            act = act.child(self.action_row(a, i == 0, cx));
        }
        let mut cards = vec![ui::card_titled("表示するもの", "image", None)
            .child(act)
            .into_any_element()];
        cards.push(
            ui::card_titled("液晶", "monitor", None)
                .child(set)
                .into_any_element(),
        );
        if let Some(a) = caps.actions.iter().find(|a| a.id == "lcd_image") {
            cards.push(self.recent_pictures(a, cx).into_any_element());
        }
        ui::grid2(cards)
    }

    /// 窓に画像がドロップされた。液晶タブを開いているときだけ受け取る。
    pub fn drop_files(&mut self, files: &[PathBuf], cx: &mut Context<Self>) {
        let Some(file) = files.first().cloned() else {
            return;
        };
        let spec = self
            .cur()
            .filter(|_| self.tab == Tab::Display && self.modal.is_none())
            .and_then(|s| s.caps.as_ref())
            .and_then(|c| c.actions.iter().find(|a| a.id == "lcd_image").cloned());
        let (Some(a), Some(id)) = (spec, self.device_id()) else {
            return lcdlib::discard(&file);
        };
        let busy = self.cur().is_some_and(|s| s.running.is_some());
        let refused = busy
            .then_some("別の操作を実行中です")
            .or(lcdlib::check(&file).err());
        if let Some(why) = refused {
            lcdlib::discard(&file);
            return self.toast(why, true, cx);
        }
        lcdlib::discard_others(&file);
        // 注意書きは、このアプリからまだ一度も送っていないときだけ出す。
        match a.confirm.clone().filter(|_| lcdlib::recent().is_empty()) {
            Some(text) => {
                let label = a.label.clone();
                let run = Rc::new(
                    move |this: &mut Shell, _: &mut Window, cx: &mut Context<Shell>| {
                        this.hub
                            .run_action(&id, &a.id, &a.label, Some(file.clone()));
                        cx.notify();
                    },
                );
                self.confirm(&label, &text, "実行", a.danger, run, cx);
            }
            None => {
                self.hub.run_action(&id, &a.id, &a.label, Some(file));
                cx.notify();
            }
        }
    }

    /// 液晶に出ているはずのもの (このアプリで最後に選んだ表示)。
    fn display_preview(&self, dragging: bool) -> impl IntoElement {
        let p = theme::pal();
        let round = div()
            .size(px(184.))
            .rounded_full()
            .border_4()
            .border_color(if dragging { p.accent } else { p.ctrl })
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center();
        let round = match lcdlib::shown() {
            Some(e) => round.child(
                img(e.thumb)
                    .size_full()
                    .rounded_full()
                    .object_fit(ObjectFit::Cover),
            ),
            None => {
                let t = self.cur().and_then(|s| self.hub.sensor_summary(&s.id));
                round.child(ui::big_number(t.unwrap_or_else(|| "水温".into()), 26.))
            }
        };
        div()
            .pt(px(18.))
            .pb(px(14.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.))
            .child(round)
            .child(ui::faint(
                "ブラウザやフォルダから、画像や GIF をここへドラッグできます",
            ))
    }

    /// 液晶に出した画像の履歴。押すとその画像に切り替える。
    fn recent_pictures(&mut self, a: &ActionSpec, cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::pal();
        let busy = self.cur().is_some_and(|s| s.running.is_some());
        let list = lcdlib::recent();
        let mut tiles = div().flex().flex_wrap().gap(px(12.)).py(px(4.));
        for (i, e) in list.iter().enumerate() {
            let (file, label) = (e.file.clone(), a.label.clone());
            tiles = tiles.child(
                ui::keyable(div().id(("lcd-recent", i)), cx)
                    .relative()
                    .size(px(64.))
                    .rounded_full()
                    .border_1()
                    .border_color(p.hair)
                    .when(busy, |d| d.opacity(0.5))
                    .when(!busy, |d| {
                        d.cursor_pointer().hover(|s| s.border_color(p.accent))
                    })
                    .child(
                        img(e.thumb.clone())
                            .size_full()
                            .rounded_full()
                            .object_fit(ObjectFit::Cover),
                    )
                    .when(e.gif, |d| {
                        d.child(
                            div()
                                .absolute()
                                .bottom(px(-2.))
                                .right(px(-2.))
                                .px(px(5.))
                                .rounded(px(theme::R_IN))
                                .bg(gpui_kit::black().opacity(0.8))
                                .text_size(px(theme::T_SMALL))
                                .text_color(gpui_kit::white())
                                .child("GIF"),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let Some(id) = this.device_id() else { return };
                        if this.cur().is_some_and(|s| s.running.is_some()) {
                            this.toast("別の操作を実行中です", true, cx);
                            return;
                        }
                        this.hub
                            .run_action(&id, "lcd_image", &label, Some(file.clone()));
                        cx.notify();
                    })),
            );
        }
        let note = if list.is_empty() {
            format!(
                "液晶に表示した画像が、新しい順に {} 個までここに残ります。",
                lcdlib::KEEP
            )
        } else {
            "押すと液晶に表示します。画像の写しはこのパソコンの中だけに保存します。".into()
        };
        ui::card_titled("最近使った画像", "clock", None).child(
            ui::body()
                .py(px(12.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .when(!list.is_empty(), |d| d.child(tiles))
                .child(ui::faint(note)),
        )
    }

    pub fn page_monitor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = theme::pal();
        let set = self.section_cards(Tab::Monitor, window, cx);
        let Some(s) = self.cur() else {
            return div();
        };
        let specs = s.caps.as_ref().map(|c| c.sensors.clone());
        let specs = specs.unwrap_or_default();
        let value = |i: usize| s.sensors.get(i).copied().flatten();

        // 同じ group を 1 枚に。先頭の値を大きく、残りは下に添える。
        let mut cards = div().flex().items_stretch().gap(px(theme::GAP));
        let mut i = 0;
        while i < specs.len() {
            let head = &specs[i];
            let end = specs[i..]
                .iter()
                .position(|x| x.group != head.group)
                .map_or(specs.len(), |n| i + n);
            let mut body = ui::body()
                .flex_1()
                .py(px(16.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(ui::big_number(head.kind.format(value(i)), 34.));
            for (j, x) in specs.iter().enumerate().take(end).skip(i + 1) {
                body = body.child(ui::sub(format!("{} {}", x.label, x.kind.format(value(j)))));
            }
            cards = cards.child(
                ui::card_titled(&head.group, icon_of(head.kind), None)
                    .flex_1()
                    .min_w_0()
                    .child(body),
            );
            i = end;
        }
        let note = match &s.sensors_err {
            Some(e) => ui::sub(format!("読み取れません — {e}")).text_color(p.warn),
            None => ui::faint("2 秒ごとに更新します。窓を閉じている間は止まります。"),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(cards)
            .child(note)
            .when(!set.is_empty(), |d| {
                d.children(set).child(ui::faint(COOLING_NOTE))
            })
    }
}
