//! 状態タブ: `Capabilities::sensors` の今の値 (水温・回転数など)。表示だけで、何も書き込まない。

use crate::app::Shell;
use crate::{theme, ui};
use devhub_core::*;
use gpui_kit::prelude::*;
use gpui_kit::*;

fn icon_of(kind: SensorKind) -> &'static str {
    match kind {
        SensorKind::Temperature => "thermometer",
        SensorKind::Speed | SensorKind::Duty => "gauge",
    }
}

impl Shell {
    pub fn page_monitor(&mut self, _cx: &mut Context<Self>) -> impl IntoElement {
        let p = theme::pal();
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
    }
}
