//! マウスの「性能」タブ — 作り直し版 (LAMZU / mouse.fit / ATK 共通、caps だけで描く)。
//!
//! レイアウト:
//! 1. 先頭の行 (全幅): ポーリングレート (+ 実測) / LOD / デバウンス — id の慣習
//!    (`polling*`, `lod`, `debounce`) で拾う。無い機種はその行を出さない。
//! 2. セクションごとのグループ (2 列)。どの行も「左に名前と説明・右に操作」で揃え、
//!    選択肢が多いときだけ操作を次の段に送る。
//!    `angle_tune` には傾くマウスの絵を添える。
//! 3. 速度連動 DPI (`MouseCaps::adaptive_dpi`) のカーブ編集。
//!
//! `SettingSpec::enabled_when` を満たさない設定は薄く表示し、理由を添えて操作させない
//! (例: 20K FPS は競技モード ON のときだけ)。

use crate::app::{CbXY, Shell, Tab};
use crate::pages::generic::{section_meta, visible, SECTIONS};
use crate::ui::{self, Btn};
use crate::{motion, theme};
use devhub_core::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::rc::Rc;

/// `enabled_when` を満たすか。満たさないときは理由。
pub fn enabled(sp: &SettingSpec, st: &DeviceState) -> Result<(), String> {
    match &sp.enabled_when {
        None => Ok(()),
        Some((id, v, note)) => {
            let ok = st.settings.get(id).is_some_and(|cur| match (cur, v) {
                (SettingValue::Bool(a), SettingValue::Bool(b)) => a == b,
                (a, b) => a.as_choice() == b.as_choice(),
            });
            if ok {
                Ok(())
            } else {
                Err(note.clone())
            }
        }
    }
}

/// 先頭の行に出す設定。
fn is_lead(id: &str) -> bool {
    id.starts_with("polling") || id == "lod" || id == "debounce"
}

impl Shell {
    /// 設定 1 件を送る (確認ダイアログと enabled_when を守る)。
    pub fn send_setting(&mut self, sp: &SettingSpec, v: SettingValue, cx: &mut Context<Self>) {
        if let Some(st) = self.cur().and_then(|s| s.state.clone()) {
            if let Err(why) = enabled(sp, &st) {
                self.toast(why, true, cx);
                return;
            }
        }
        let change = Change::Setting {
            id: sp.id.clone(),
            value: v,
        };
        if let Some(msg) = sp.confirm.clone() {
            let c2 = change.clone();
            self.confirm(
                "確認",
                &msg,
                "変更する",
                false,
                Rc::new(move |this, _, cx| this.apply(c2.clone(), cx)),
                cx,
            );
        } else {
            self.apply(change, cx);
        }
    }

    pub fn page_performance(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(s) = self.cur() else {
            return div().into_any_element();
        };
        let (Some(caps), Some(state)) = (s.caps.clone(), s.state.clone()) else {
            return div().into_any_element();
        };
        // マウス以外 (キーボード等) は従来の自動カード。
        if caps.keyboard.is_some() || caps.mouse.is_none() {
            return self.page_performance_legacy(window, cx).into_any_element();
        }
        let specs: Vec<SettingSpec> = caps
            .settings
            .iter()
            .filter(|sp| {
                crate::app::tab_of_section(&sp.section, caps.keyboard.is_some()) == Tab::Performance
                    && visible(sp, &state)
            })
            .cloned()
            .collect();

        // ---- 1. 先頭の行
        let mut lead: Vec<SettingSpec> = specs.iter().filter(|s| is_lead(&s.id)).cloned().collect();
        lead.sort_by_key(|s| match s.id.as_str() {
            "lod" => 1,
            "debounce" => 2,
            _ => 0,
        });
        let mut top = ui::body();
        for (i, sp) in lead.iter().enumerate() {
            top = top.child(self.lead_row(sp, &state, i == 0, cx));
        }

        // ---- 2. セクションのグループ
        let mut cards: Vec<AnyElement> = vec![];
        let mut order: Vec<String> = SECTIONS.iter().map(|s| s.0.to_string()).collect();
        for sp in &specs {
            if !order.contains(&sp.section) {
                order.push(sp.section.clone());
            }
        }
        for sec in order {
            let list: Vec<SettingSpec> = specs
                .iter()
                .filter(|s| s.section == sec && !is_lead(&s.id))
                .cloned()
                .collect();
            let actions: Vec<ActionSpec> = caps
                .actions
                .iter()
                .filter(|a| {
                    a.section == sec
                        && crate::app::tab_of_section(&a.section, false) == Tab::Performance
                        && !a.id.ends_with("_finish")
                })
                .cloned()
                .collect();
            if !list.is_empty() || !actions.is_empty() {
                cards.push(self.perf_section(&sec, &list, &actions, &state, window, cx));
            }
            // 速度連動 DPI はセンサーの直後。
            if sec == section::SENSOR {
                if let Some(c) = self.adaptive_card(&caps, &state, cx) {
                    cards.push(c);
                }
            }
        }

        let mut col = div().flex().flex_col().gap(px(theme::GAP));
        if !lead.is_empty() {
            col = col.child(top);
        }
        col.child(ui::grid2(cards)).into_any_element()
    }

    // ------------------------------------------------------------ 先頭の行

    /// 全幅の行。よく触る 3 つなので、選択肢はすべて並べて 1 クリックで変えられるようにする。
    fn lead_row(
        &mut self,
        sp: &SettingSpec,
        st: &DeviceState,
        first: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let dis = enabled(sp, st).err();
        let v = st.settings.get(&sp.id).cloned();
        let control: AnyElement = match (&sp.kind, v) {
            (SettingKind::Choice { options }, Some(v)) => {
                let cur = v.as_choice();
                let sel = options.iter().position(|o| o.value == cur);
                let labels: Vec<String> = options.iter().map(|o| o.label.clone()).collect();
                let w = ui::seg_width(&labels, 26.).min(620.);
                let (sp2, opts) = (sp.clone(), options.clone());
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .when_some(self.poll_live(sp), |d, l| d.child(ui::faint(l)))
                    .child(
                        ui::segmented(
                            &format!("lead-{}", sp.id),
                            &labels,
                            sel.unwrap_or(usize::MAX),
                            cx,
                            move |this, i, cx| {
                                if Some(i) != sel {
                                    this.send_setting(
                                        &sp2,
                                        SettingValue::Choice(opts[i].value),
                                        cx,
                                    );
                                }
                            },
                        )
                        .w(px(w)),
                    )
                    .into_any_element()
            }
            (
                SettingKind::Slider {
                    min,
                    max,
                    step,
                    unit,
                },
                Some(v),
            ) => {
                let (min, max, step) = (*min, *max, *step);
                let cur = v.as_num();
                let (dn, up) = (sp.clone(), sp.clone());
                let go = move |this: &mut Shell,
                               sp: &SettingSpec,
                               delta: f32,
                               cx: &mut Context<Shell>| {
                    let nv = ui::quantize(cur + delta, min, max, step);
                    if (nv - cur).abs() > step * 0.5 {
                        this.send_setting(sp, SettingValue::Num(nv), cx);
                    }
                };
                ui::stepper_custom(
                    &format!("lead-{}", sp.id),
                    ui::fmt_num(cur, step, unit),
                    cur > min + step * 0.5,
                    cur < max - step * 0.5,
                    cx,
                    move |this, cx| go(this, &dn, -step, cx),
                    move |this, cx| go(this, &up, step, cx),
                )
                .into_any_element()
            }
            (SettingKind::Toggle, Some(v)) => self.toggle_of(sp, v.as_bool(), cx),
            (_, None) => ui::faint("読み取れません").into_any_element(),
        };
        inline(sp, dis, first, control)
    }

    /// ポーリング実測 (Raw Input) のひとこと。
    fn poll_live(&self, sp: &SettingSpec) -> Option<String> {
        if !sp.id.starts_with("polling") {
            return None;
        }
        let st = self.cur()?.poll.clone()?;
        let v = st.peak_hz.or(st.seg_hz).unwrap_or(st.hz);
        Some(if !self.last_window_active {
            "実測: 背面では OS が制限中".to_string()
        } else if v < 1. {
            "実測: マウスを動かすと表示".to_string()
        } else {
            format!("実測ピーク {v:.0} Hz")
        })
    }

    fn toggle_of(&mut self, sp: &SettingSpec, on: bool, cx: &mut Context<Self>) -> AnyElement {
        let sp = sp.clone();
        ui::toggle(format!("tg-{}", sp.id), on, cx, move |this, nv, cx| {
            this.send_setting(&sp, SettingValue::Bool(nv), cx)
        })
        .into_any_element()
    }

    // ------------------------------------------------------------ セクション

    fn perf_section(
        &mut self,
        sec: &str,
        list: &[SettingSpec],
        actions: &[ActionSpec],
        st: &DeviceState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (title, icon) = section_meta(sec);
        let toggles: Vec<&SettingSpec> = list
            .iter()
            .filter(|s| matches!(s.kind, SettingKind::Toggle))
            .collect();
        let others: Vec<&SettingSpec> = list
            .iter()
            .filter(|s| !matches!(s.kind, SettingKind::Toggle))
            .collect();
        let mut body = ui::body();
        let mut first = true;
        for sp in toggles.into_iter().chain(others) {
            body = body.child(self.perf_row(sp, st, first, window, cx));
            first = false;
        }
        for a in actions {
            body = body.child(self.action_row(a, first, cx));
            first = false;
        }
        ui::card_titled(title, icon, None)
            .child(body)
            .into_any_element()
    }

    /// 設定 1 行。選択肢が多いときだけ 2 段になる。
    fn perf_row(
        &mut self,
        sp: &SettingSpec,
        st: &DeviceState,
        first: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = theme::pal();
        let dis = enabled(sp, st).err();
        let v = st.settings.get(&sp.id).cloned();
        match (&sp.kind, v) {
            (_, None) => inline(
                sp,
                dis,
                first,
                ui::faint("読み取れません").into_any_element(),
            ),
            (SettingKind::Toggle, Some(v)) => {
                let t = self.toggle_of(sp, v.as_bool(), cx);
                inline(sp, dis, first, t)
            }
            (SettingKind::Choice { options }, Some(v)) => {
                let cur = v.as_choice();
                let sel = options.iter().position(|o| o.value == cur);
                let labels: Vec<String> = options.iter().map(|o| o.label.clone()).collect();
                let w = ui::seg_width(&labels, 26.);
                let (sp2, opts) = (sp.clone(), options.clone());
                if w <= 440. {
                    let seg = ui::segmented(
                        &format!("ch-{}", sp.id),
                        &labels,
                        sel.unwrap_or(usize::MAX),
                        cx,
                        move |this, i, cx| {
                            if Some(i) != sel {
                                this.send_setting(&sp2, SettingValue::Choice(opts[i].value), cx);
                            }
                        },
                    );
                    if w <= 230. {
                        return inline(sp, dis, first, seg.w(px(w)).into_any_element());
                    }
                    return stacked(sp, dis, first, seg.into_any_element());
                }
                let mut chips = div().flex().flex_wrap().gap(px(6.));
                for o in options {
                    let on = o.value == cur;
                    let (sp2, val) = (sp.clone(), o.value);
                    chips = chips.child(
                        div()
                            .id(ElementId::Name(format!("ch-{}-{}", sp.id, o.value).into()))
                            .px(px(12.))
                            .py(px(6.))
                            .rounded(px(theme::R_CTRL))
                            .cursor_pointer()
                            .text_size(px(theme::T_HEAD))
                            .map(|d| ui::pick(d, on, cx))
                            .child(o.label.clone())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !on {
                                    this.send_setting(&sp2, SettingValue::Choice(val), cx);
                                }
                            })),
                    );
                }
                stacked(sp, dis, first, chips.into_any_element())
            }
            (
                SettingKind::Slider {
                    min,
                    max,
                    step,
                    unit,
                },
                Some(v),
            ) => {
                let (min, max, step) = (*min, *max, *step);
                let cur = v.as_num();
                let fid = format!("perf-{}", sp.id);
                let (sp2, sp3) = (sp.clone(), sp.clone());
                let inp = self.num_field(
                    &fid,
                    cur,
                    min,
                    max,
                    step,
                    unit,
                    window,
                    cx,
                    Rc::new(move |this, nv, cx| this.send_setting(&sp2, SettingValue::Num(nv), cx)),
                );
                let slider =
                    ui::slider(&fid, cur, min, max, step, None, cx, move |this, nv, cx| {
                        if (nv - cur).abs() >= step * 0.5 {
                            this.send_setting(&sp3, SettingValue::Num(nv), cx);
                        }
                    });
                // 傾くマウスの絵 (公式と同じく角度をそのまま回転で見せる)。
                let tilt = (sp.id == "angle_tune").then(|| {
                    ui::icon("mouse", 22., p.fg)
                        .with_transformation(Transformation::rotate(radians(cur.to_radians())))
                });
                let line = div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .children(tilt)
                    .child(div().w(px(150.)).child(slider))
                    .child(
                        div()
                            .w(px(72.))
                            .flex_none()
                            .child(gpui_kit::component::input::Input::new(&inp)),
                    );
                inline(sp, dis, first, line.into_any_element())
            }
        }
    }

    // ------------------------------------------------------------ 速度連動 DPI

    fn adaptive_card(
        &mut self,
        caps: &Capabilities,
        st: &DeviceState,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let ac = caps.mouse.as_ref()?.adaptive_dpi.clone()?;
        let curve = st.mouse.as_ref()?.adaptive.clone()?;
        let p = theme::pal();
        let send = |this: &mut Shell, c: AdaptiveCurve, cx: &mut Context<Shell>| {
            this.apply(Change::Adaptive(c), cx);
        };
        // 有効/無効
        let c_on = curve.clone();
        let toggle = ui::toggle("ada-on", curve.enabled, cx, move |this, v, cx| {
            let mut c = c_on.clone();
            c.enabled = v;
            send(this, c, cx);
        });
        // プリセット
        let cur_preset = ac.presets.iter().position(|(_, pts)| *pts == curve.points);
        let mut presets = div().flex().flex_wrap().gap(px(6.));
        for (i, (name, pts)) in ac.presets.iter().enumerate() {
            let on = cur_preset == Some(i);
            let (pts, en) = (pts.clone(), curve.enabled);
            presets = presets.child(
                div()
                    .id(ElementId::Name(format!("ada-pre-{i}").into()))
                    .px(px(12.))
                    .py(px(6.))
                    .rounded(px(theme::R_CTRL))
                    .cursor_pointer()
                    .text_size(px(theme::T_HEAD))
                    .map(|d| ui::pick(d, on, cx))
                    .child(name.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        send(
                            this,
                            AdaptiveCurve {
                                enabled: en,
                                points: pts.clone(),
                            },
                            cx,
                        );
                    })),
            );
        }
        presets = presets.child(
            div()
                .px(px(12.))
                .py(px(6.))
                .rounded(px(theme::R_CTRL))
                .text_size(px(theme::T_HEAD))
                .border_1()
                .border_color(if cur_preset.is_none() { p.fg } else { p.hair })
                .text_color(if cur_preset.is_none() { p.fg } else { p.faint })
                .child("カスタム"),
        );
        // 点の追加/削除
        let n = curve.points.len();
        let c_add = curve.clone();
        let c_del = curve.clone();
        let smax = ac.speed_max;
        let pts_tools = div()
            .flex()
            .gap(px(6.))
            .child(ui::button(
                "ada-add",
                "点を追加",
                Some("plus"),
                Btn::Ghost,
                cx,
                move |this, _, cx| {
                    let mut c = c_add.clone();
                    if c.points.len() >= ac.max_points {
                        this.toast(format!("点は最大 {} 個です", ac.max_points), true, cx);
                        return;
                    }
                    let last = c.points.last().copied().unwrap_or(AdaptivePoint {
                        speed: 0,
                        ratio: 1.,
                    });
                    let speed = (last.speed + 15).min(smax);
                    if speed <= last.speed {
                        this.toast("右端に空きがありません", true, cx);
                        return;
                    }
                    c.points.push(AdaptivePoint {
                        speed,
                        ratio: last.ratio,
                    });
                    send(this, c, cx);
                },
            ))
            .child(ui::button(
                "ada-del",
                "点を削除",
                Some("minus"),
                Btn::Ghost,
                cx,
                move |this, _, cx| {
                    let mut c = c_del.clone();
                    if c.points.len() <= ac.min_points {
                        this.toast(format!("点は最低 {} 個必要です", ac.min_points), true, cx);
                        return;
                    }
                    c.points.pop();
                    send(this, c, cx);
                },
            ));
        let graph = self.adaptive_graph(&ac, &curve, cx);
        let pts_txt = curve
            .points
            .iter()
            .enumerate()
            .map(|(i, p)| format!("P{} {}→×{:.2}", i + 1, p.speed, p.ratio))
            .collect::<Vec<_>>()
            .join("  ·  ");
        let body = ui::body()
            .pt(px(6.))
            .gap(px(10.))
            .child(ui::row_first(
                "有効",
                Some("マウスの速度に応じて DPI を自動で変えます (倍率 1.0 = そのまま)"),
                toggle,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(ui::faint("プリセット"))
                    .child(presets),
            )
            .child(div().when(!curve.enabled, |d| d.opacity(0.5)).child(graph))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(pts_tools)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(160.))
                            .text_size(px(theme::T_SMALL))
                            .text_color(p.faint)
                            .child(format!("{n} 点 · 点をドラッグして調整 · {pts_txt}")),
                    ),
            );
        Some(
            ui::card_titled("AdaDPI (速度連動 DPI)", "chart-spline", None)
                .child(body)
                .into_any_element(),
        )
    }

    fn adaptive_graph(
        &mut self,
        ac: &AdaptiveCaps,
        curve: &AdaptiveCurve,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = theme::pal();
        let (smax, rmax) = (ac.speed_max as f32, ac.ratio_max);
        let pts: Vec<(f32, f32)> = curve
            .points
            .iter()
            .map(|q| (q.speed as f32 / smax, q.ratio / rmax))
            .collect();
        let pts2 = pts.clone();
        let grid = theme::alpha(p.faint, 0.15);
        let one = theme::alpha(p.faint, 0.45);
        let accent = p.accent;
        let one_y = 1. / rmax;
        let cv = canvas(
            move |_, _, _| pts2.clone(),
            move |b, pts, w, _| {
                let (wd, h) = (f32::from(b.size.width), f32::from(b.size.height));
                let at = |x: f32, y: f32| b.origin + point(px(wd * x), px(h * (1. - y)));
                for i in 1..7 {
                    let x = i as f32 / 7.;
                    let mut pb = PathBuilder::stroke(px(1.));
                    pb.move_to(at(x, 0.));
                    pb.line_to(at(x, 1.));
                    if let Ok(path) = pb.build() {
                        w.paint_path(path, grid);
                    }
                }
                let mut pb = PathBuilder::stroke(px(1.));
                pb.move_to(at(0., one_y));
                pb.line_to(at(1., one_y));
                if let Ok(path) = pb.build() {
                    w.paint_path(path, one);
                }
                if pts.is_empty() {
                    return;
                }
                // 塗り + 線 (最後の点から右端までは水平に延長)。
                let mut pf = PathBuilder::fill();
                pf.move_to(at(0., 0.));
                pf.line_to(at(0., pts[0].1));
                for &(x, y) in &pts {
                    pf.line_to(at(x, y));
                }
                pf.line_to(at(1., pts[pts.len() - 1].1));
                pf.line_to(at(1., 0.));
                pf.close();
                if let Ok(path) = pf.build() {
                    w.paint_path(path, theme::alpha(accent, 0.12));
                }
                let mut pb = PathBuilder::stroke(px(2.2));
                pb.move_to(at(0., pts[0].1));
                for &(x, y) in &pts {
                    pb.line_to(at(x, y));
                }
                pb.line_to(at(1., pts[pts.len() - 1].1));
                if let Ok(path) = pb.build() {
                    w.paint_path(path, accent);
                }
            },
        )
        .absolute()
        .inset_0();
        let mut plot = div()
            .id("ada-plot")
            .relative()
            .h(px(170.))
            .rounded(px(theme::R_CTRL))
            .bg(theme::alpha(p.faint, 0.05))
            .border_1()
            .border_color(p.hair)
            .child(cv)
            .child(motion::track("ada-graph"));
        for (i, &(x, y)) in pts.iter().enumerate() {
            plot = plot.child(
                div()
                    .absolute()
                    .left(relative(x))
                    .top(relative(1. - y))
                    .ml(px(-9.))
                    .mt(px(-9.))
                    .size(px(18.))
                    .rounded_full()
                    .bg(p.accent)
                    .border_2()
                    .border_color(theme::hex(0xffffff, 0.9))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(9.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme::hex(0x0b1020, 1.))
                    .child(format!("{}", i + 1)),
            );
        }
        // ドラッグ: 最寄りの点を掴んで (速度, 倍率) を動かす。速度は隣の点の間に制限。
        let base = curve.clone();
        let (min_pts, max_pts) = (ac.min_points, ac.max_points);
        let _ = (min_pts, max_pts);
        let ac2 = ac.clone();
        plot = plot.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                motion::set_down(true);
                let Some(r) = motion::rect("ada-graph") else {
                    return;
                };
                let (mx, my) = (
                    f32::from(e.position.x) - r[0],
                    f32::from(e.position.y) - r[1],
                );
                let near = base
                    .points
                    .iter()
                    .enumerate()
                    .map(|(i, q)| {
                        let dx = q.speed as f32 / ac2.speed_max as f32 * r[2] - mx;
                        let dy = (1. - q.ratio / ac2.ratio_max) * r[3] - my;
                        (i, dx * dx + dy * dy)
                    })
                    .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
                    .map(|x| x.0);
                let Some(i) = near else { return };
                let base2 = base.clone();
                let ac3 = ac2.clone();
                let f: CbXY = Rc::new(move |this, tx, ty, cx| {
                    let mut c = base2.clone();
                    let lo = if i == 0 { 0 } else { c.points[i - 1].speed + 1 };
                    let hi = if i + 1 < c.points.len() {
                        c.points[i + 1].speed.saturating_sub(1)
                    } else {
                        ac3.speed_max
                    };
                    let speed = ((tx * ac3.speed_max as f32).round() as u16).clamp(lo, hi.max(lo));
                    let ratio = ((ty * ac3.ratio_max) * 20.).round() / 20.;
                    c.points[i] = AdaptivePoint {
                        speed,
                        ratio: ratio.clamp(0., ac3.ratio_max),
                    };
                    let cur = this
                        .cur()
                        .and_then(|s| s.state.as_ref())
                        .and_then(|s| s.mouse.as_ref())
                        .and_then(|m| m.adaptive.clone());
                    if cur.as_ref() != Some(&c) {
                        this.apply(Change::Adaptive(c), cx);
                    }
                });
                this.begin_drag_xy("ada-graph", f, e.position, cx);
            }),
        );
        // 軸の目盛り
        let xlab = div()
            .flex()
            .justify_between()
            .text_size(px(10.))
            .text_color(p.faint)
            .children((0..=7).map(|i| div().child(format!("{}", (smax as u32) * i / 7))));
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(px(10.))
                    .text_color(p.faint)
                    .child(format!("倍率 ×{rmax:.1}"))
                    .child("─ 1.0 = 等倍"),
            )
            .child(plot)
            .child(xlab)
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(p.faint)
                    .child("← 遅い     マウスの速度     速い →"),
            )
    }
}

/// 説明。触れないときは代わりに理由を出す。
fn help_of(sp: &SettingSpec, dis: &Option<String>) -> Option<Div> {
    match dis {
        Some(why) => Some(ui::faint(why.clone()).text_color(theme::pal().warn)),
        None => sp.help.clone().map(ui::faint),
    }
}

/// 左に名前と説明、右に操作。
fn inline(sp: &SettingSpec, dis: Option<String>, first: bool, control: AnyElement) -> Div {
    let help = help_of(sp, &dis);
    let control = div().when(dis.is_some(), |d| d.opacity(0.4)).child(control);
    ui::row_with(&sp.label, help, control).when(first, |d| d.border_t_0())
}

/// 上に名前と説明、下に操作 (選択肢が多いとき)。
fn stacked(sp: &SettingSpec, dis: Option<String>, first: bool, control: AnyElement) -> Div {
    let help = help_of(sp, &dis);
    let off = dis.is_some();
    div()
        .flex()
        .flex_col()
        .pb(px(10.))
        .when(!first, |d| d.border_t_1().border_color(theme::pal().hair))
        .child(ui::row_with(&sp.label, help, div()).border_t_0())
        .child(div().when(off, |d| d.opacity(0.4)).child(control))
}
