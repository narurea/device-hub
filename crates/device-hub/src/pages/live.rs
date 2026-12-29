//! ライブライティング (DirectDrive) — 公式に無い PC 駆動のキー照明。
//!
//! エンジンは `crate::livefx`。ここは (1) 30fps ティッカーから呼ばれる `fx_tick`
//! (タブ/デバイスを離れても・最小化中も動く) と (2) 設定画面。

use crate::app::{Route, Shell, Tab};
use crate::livefx::{focus_preset, FxMode, FOCUS_PRESETS};
use crate::procmon::foreground_app;

/// Caps Lock のトグル状態。
#[cfg(windows)]
fn caps_lock_on() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CAPITAL};
    unsafe { GetAsyncKeyState(VK_CAPITAL.0 as i32) & 1 != 0 }
}
#[cfg(not(windows))]
fn caps_lock_on() -> bool {
    false
}
use crate::pages::keyboard::Cap;
use crate::ui::{self, Btn};
use crate::{overlay, theme};
use devhub_core::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// 主色・副色・背景のクイックパレット。
const SWATCHES: [u32; 10] = [
    0x4cb4ff, 0x34d6a8, 0xa98bff, 0xff8a5c, 0xff5c8a, 0xf5c24c, 0xffffff, 0xff2a2a, 0x22c55e,
    0x2a5bff,
];

impl Shell {
    // ------------------------------------------------------------ 実行

    pub fn fx_start(&mut self, id: DeviceId, cx: &mut Context<Self>) {
        self.fx = Default::default();
        self.fx_last = Instant::now();
        self.prefs.livefx.device = Some(id.0.clone());
        self.prefs.save();
        self.hub.set_travel(&id, true);
        self.hub.set_dd(&id, true);
        self.fx_on = Some(id);
        cx.notify();
    }

    pub fn fx_stop(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.fx_on.take() {
            self.hub.set_dd(&id, false);
            // テスト/トリガー画面で同じデバイスを見ているなら測定は続ける。
            let watching = self.device_id().as_ref() == Some(&id)
                && matches!(self.tab, Tab::Test | Tab::Trigger);
            if !watching {
                self.hub.set_travel(&id, false);
            }
        }
        cx.notify();
    }

    /// 30fps ティッカーから毎回呼ばれる。止まっていれば何もしない。
    pub fn fx_tick(&mut self, cx: &mut Context<Self>) {
        // 起動時の自動開始 (対象デバイスの読み込みが終わったら 1 回だけ)。
        if !self.fx_autostarted && self.fx_on.is_none() && self.prefs.livefx.autostart {
            if let Some(dev) = self.prefs.livefx.device.clone() {
                let id = DeviceId(dev);
                if self
                    .hub
                    .session(&id)
                    .is_some_and(|s| s.caps.is_some() && s.state.is_some())
                {
                    self.fx_autostarted = true;
                    self.fx_start(id, cx);
                }
            }
        }
        let Some(id) = self.fx_on.clone() else {
            return;
        };
        let Some(s) = self.hub.session(&id) else {
            return; // 切断中: 再接続を待つ
        };
        if s.switching_profile || !s.ready() {
            return; // 確認済みの構成を再読するまでフレームを生成しない。
        }
        let (Some(caps), Some(state)) = (s.caps.clone(), s.state.clone()) else {
            return;
        };
        let Some(kc) = caps.keyboard.clone() else {
            return;
        };
        let (travel_on, dd_on) = (s.travel_on, s.dd_on);
        let depths = s.travel.clone();
        let tmax = s.travel_max;
        // DirectDrive が外から止まった (送信失敗など) → ライブも止める。
        if !dd_on {
            if self.fx.armed {
                self.fx_on = None;
                self.hub.set_travel(&id, false);
                self.toast(
                    "DirectDrive が止まったため、ライブライティングを停止しました",
                    true,
                    cx,
                );
                return;
            }
            self.hub.set_dd(&id, true);
        } else {
            self.fx.armed = true;
        }
        // 測定が止まった (失敗) → 2 秒おきに再開を試す。
        if !travel_on
            && self
                .fx
                .rearm
                .is_none_or(|t| t.elapsed() > Duration::from_secs(2))
        {
            self.fx.rearm = Some(Instant::now());
            self.hub.set_travel(&id, true);
        }
        let act: Vec<f32> = state
            .keyboard
            .as_ref()
            .map(|k| k.perf.iter().map(|p| p.actuation).collect())
            .unwrap_or_default();
        let nominal = kc.perf.as_ref().map(|p| p.travel).unwrap_or(4.);
        // 実測の底が浅い個体に合わせる (公称より深くは押せない)。
        let full = if tmax > 1.5 {
            tmax.min(nominal)
        } else {
            nominal
        };
        let dt = self.fx_last.elapsed().as_secs_f32().min(0.2);
        self.fx_last = Instant::now();
        let cfg = self.prefs.livefx.clone();
        let env = self.fx_env(&cfg);
        let frame = self.fx.frame(&cfg, &kc, &depths, &act, full, dt, &env);
        let cells: BTreeMap<usize, Rgb> = if cfg.hybrid {
            // ハイブリッド: 無効セル (背景色と同じ) は送らずファームの
            // エフェクトに任せる。離れたセルはドライバが [5,4] で解放する。
            let off = crate::livefx::off_color(&cfg);
            frame
                .iter()
                .copied()
                .enumerate()
                .filter(|(_, c)| *c != off)
                .collect()
        } else {
            frame.iter().copied().enumerate().collect()
        };
        self.hub.dd_frame(&id, cells);
        if self.tab == Tab::Live && self.route == Route::Device(id) {
            cx.notify();
        }
    }

    /// フレーム計算の外部入力 (CapsLock / 電池 / 音 / 前面アプリ)。
    fn fx_env(&self, cfg: &crate::livefx::FxPrefs) -> crate::livefx::FxEnv {
        let caps_lock = caps_lock_on();
        // 他のワイヤレス機を含む最低電池 (このキーボード自身も対象)。
        let battery = self
            .hub
            .devices
            .iter()
            .filter_map(|d| d.battery.and_then(|b| b.percent.map(|pc| (pc, b.charging))))
            .min_by_key(|(pc, _)| *pc);
        let audio = if cfg.mode == FxMode::Audio {
            crate::audio::start();
            crate::audio::bands()
        } else {
            Vec::new()
        };
        let fg_app = foreground_app();
        let app_focus = if cfg.mode == FxMode::AppFocus {
            fg_app
                .as_deref()
                .and_then(|exe| cfg.app_map.iter().find(|(m, _)| exe.contains(m.as_str())))
                .map(|(_, preset)| focus_preset(preset))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        crate::livefx::FxEnv {
            caps_lock,
            battery,
            audio,
            app_focus,
            fg_app,
        }
    }

    // ------------------------------------------------------------ 画面

    pub fn page_live(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _ = window;
        let p = theme::pal();
        let Some(id) = self.device_id() else {
            return div();
        };
        let Some(kc) = self
            .cur()
            .and_then(|s| s.caps.as_ref())
            .and_then(|c| c.keyboard.clone())
        else {
            return div().child(ui::faint("キーボード情報を読み込み中…"));
        };
        let running_here = self.fx_on.as_ref() == Some(&id);
        let running_other = self.fx_on.is_some() && !running_here;
        let cfg = self.prefs.livefx.clone();

        // ---- ヘッダー: 開始/停止 ----
        let status = if running_here {
            ui::chip("動作中", p.ok)
        } else if running_other {
            ui::chip("別のデバイスで動作中", p.warn)
        } else {
            ui::chip("停止中", p.faint)
        };
        let id2 = id.clone();
        let toggle_btn = if running_here {
            ui::button(
                "fx-stop",
                "停止",
                Some("square"),
                Btn::Glass,
                cx,
                |this, _, cx| this.fx_stop(cx),
            )
        } else {
            ui::button(
                "fx-start",
                "開始",
                Some("play"),
                Btn::Primary,
                cx,
                move |this, _, cx| {
                    this.fx_stop(cx);
                    this.fx_start(id2.clone(), cx);
                },
            )
        };
        let trailing = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(status)
            .child(toggle_btn);

        // ---- モード (4+3 の2行) ----
        let mut modes = div().flex().flex_col().gap(px(8.));
        for chunk in FxMode::ALL.chunks(4) {
            let mut row = div().flex().gap(px(8.));
            for &m in chunk {
                let on = cfg.mode == m;
                row = row.child(
                    div()
                        .id(ElementId::Name(format!("fx-mode-{m:?}").into()))
                        .flex_1()
                        .min_w_0()
                        .p(px(12.))
                        .rounded(px(theme::R_CTRL))
                        .cursor_pointer()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .map(|d| ui::pick(d, on, cx))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(ui::icon(m.icon(), 16., if on { p.fg } else { p.sub }))
                                .child(
                                    div()
                                        .text_size(px(theme::T_HEAD))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(if on { p.fg } else { p.sub })
                                        .child(m.label()),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(theme::T_SMALL))
                                .text_color(p.faint)
                                .child(m.desc()),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.prefs.livefx.mode = m;
                            this.prefs.save();
                            cx.notify();
                        })),
                );
            }
            modes = modes.child(row);
        }

        // ---- プレビュー (実際に送っている色) ----
        let frame = if running_here {
            self.fx.last.clone()
        } else {
            vec![]
        };
        let depths = self.cur().map(|s| s.travel.clone()).unwrap_or_default();
        let full = kc.perf.as_ref().map(|p| p.travel).unwrap_or(4.).max(0.5);
        let focus_mode = cfg.mode == FxMode::Focus;
        // 強調中のキー列 (Focus=手動、AppFocus=前面アプリから解決)。
        let sel_keys: Vec<String> = match cfg.mode {
            FxMode::AppFocus => foreground_app()
                .as_deref()
                .and_then(|exe| {
                    cfg.app_map
                        .iter()
                        .find(|(m, _)| exe.contains(m.as_str()))
                        .map(|(_, pr)| focus_preset(pr))
                })
                .unwrap_or_else(|| cfg.focus.clone()),
            _ => cfg.focus.clone(),
        };
        let off = cfg.hybrid.then(|| crate::livefx::off_color(&cfg));
        let caps_v: Vec<Cap> = kc
            .layout
            .iter()
            .enumerate()
            .map(|(i, k)| {
                let tint = frame
                    .get(i)
                    .map(|c| {
                        // ハイブリッド: ファームに任せるセルは薄く表示。
                        if Some(*c) == off {
                            theme::alpha(p.faint, 0.10)
                        } else {
                            theme::alpha(theme::rgb_of(*c), 0.9)
                        }
                    })
                    .or_else(|| {
                        // 停止中は設定のイメージ (キー強調のみ意味がある)
                        (focus_mode && sel_keys.iter().any(|l| l.eq_ignore_ascii_case(&k.label)))
                            .then(|| theme::alpha(theme::rgb_of(cfg.a), 0.7))
                    });
                Cap {
                    top: k.label.clone(),
                    tint,
                    depth: running_here
                        .then(|| depths.get(i).map(|d| (d / full).clamp(0., 1.)))
                        .flatten(),
                    selected: focus_mode
                        && sel_keys.iter().any(|l| l.eq_ignore_ascii_case(&k.label)),
                    badge: (cfg.mode == FxMode::Heat && running_here)
                        .then(|| self.fx.heat.get(i).copied().filter(|h| *h > 0))
                        .flatten()
                        .map(|h| h.to_string()),
                    ..Default::default()
                }
            })
            .collect();
        let labels: Vec<String> = kc.layout.iter().map(|k| k.label.clone()).collect();
        let view = self.keyboard_view(
            "fx-preview",
            &kc,
            caps_v,
            cx,
            Rc::new(move |this, i, _, cx| {
                // キー強調モードではクリックで点灯キーを追加/削除。
                if this.prefs.livefx.mode != FxMode::Focus {
                    return;
                }
                let l = labels[i].clone();
                let f = &mut this.prefs.livefx.focus;
                if let Some(pos) = f.iter().position(|x| x.eq_ignore_ascii_case(&l)) {
                    f.remove(pos);
                } else {
                    f.push(l);
                }
                this.prefs.save();
                cx.notify();
            }),
        );
        let hint = match cfg.mode {
            FxMode::Focus => "キーをクリックで点灯キーを追加/削除",
            FxMode::Status => {
                "CapsLock で Caps キー点灯 / ワイヤレス機の電池が 40% を切ると数字行がゲージになります"
            }
            FxMode::Audio => "PC で再生中の音のスペクトルをキーボードに映します (ハイブリッド推奨)",
            FxMode::AppFocus => "前面アプリに合わせて強調キーが自動で切り替わります (下で割り当て)",
            _ if running_here && cfg.hybrid => {
                "暗いキーはキーボード側のエフェクトです — 押したキーだけ PC 駆動します"
            }
            _ if running_here => "いま実機に流している色です (押し込み深さはバーで表示)",
            _ => "「開始」を押すと実機のキーが光り始めます",
        };
        let main = ui::card_titled("ライブライティング", "zap", Some(trailing.into_any_element())).child(
            ui::body()
                .pt(px(14.))
                .pb(px(14.))
                .gap(px(12.))
                .child(div().text_size(px(theme::T_SMALL)).text_color(p.sub).child(
                    "公式アプリに無い機能: 押し込み深さを読みながら PC から LED を直接駆動します (DirectDrive)。\
                     タブを移動しても・最小化しても動き続け、停止するとキーボード本来の点灯に戻ります。",
                ))
                .child(modes)
                .child(view)
                .child(ui::faint(hint)),
        );

        // ---- カスタマイズ ----
        let mut body = ui::body();
        body = body.child(ui::row_first(
            if matches!(cfg.mode, FxMode::Depth) {
                "浅い押下の色"
            } else {
                "主色"
            },
            Some(match cfg.mode {
                FxMode::Depth => "押し始め〜作動点までの色",
                FxMode::Focus | FxMode::AppFocus => "強調するキーの色",
                FxMode::Ripple => "波紋の外側の色",
                FxMode::Audio => "スペクトルの低い側の色",
                FxMode::Status => "使いません (インジケータは副色)",
                FxMode::Heat => "ヒートマップでは使いません",
            }),
            self.fx_swatches("fx-a", cfg.a, |c| &mut c.a, window, cx),
        ));
        body = body.child(ui::row(
            if matches!(cfg.mode, FxMode::Depth) {
                "作動後の色"
            } else {
                "押下時の色"
            },
            Some("作動点を越えた / 押した瞬間の色"),
            self.fx_swatches("fx-b", cfg.b, |c| &mut c.b, window, cx),
        ));
        body = body.child(ui::row(
            "キーボードのエフェクトを背景に使う",
            Some("ハイブリッド: 押したキー/強調だけ PC 駆動し、他のキーはファーム本来の点灯が続きます (実機で動作確認済み)"),
            ui::toggle("fx-hybrid", cfg.hybrid, cx, |this, v, cx| {
                this.prefs.livefx.hybrid = v;
                this.prefs.save();
                cx.notify();
            }),
        ));
        if !cfg.hybrid {
            body = body.child(ui::row(
                "背景色",
                Some("何もしていないキーの色"),
                self.fx_swatches("fx-base", cfg.base, |c| &mut c.base, window, cx),
            ));
            body = body.child(ui::row(
                "背景の明るさ",
                None,
                div().child(ui::slider_value(
                    "fx-base-lv",
                    cfg.base_level as f32,
                    0.,
                    100.,
                    1.,
                    "%",
                    cx,
                    |this, v, cx| {
                        this.prefs.livefx.base_level = v as u8;
                        this.prefs.save();
                        cx.notify();
                    },
                )),
            ));
        }
        body = body.child(ui::row(
            "全体の明るさ",
            None,
            div().child(ui::slider_value(
                "fx-bright",
                cfg.brightness as f32,
                5.,
                100.,
                1.,
                "%",
                cx,
                |this, v, cx| {
                    this.prefs.livefx.brightness = v as u8;
                    this.prefs.save();
                    cx.notify();
                },
            )),
        ));
        body = body.child(ui::row(
            "残光",
            Some("離したあと光が消えるまでの時間"),
            div().child(ui::slider_value(
                "fx-decay",
                cfg.decay_ms as f32,
                0.,
                2000.,
                10.,
                "ms",
                cx,
                |this, v, cx| {
                    this.prefs.livefx.decay_ms = v as u32;
                    this.prefs.save();
                    cx.notify();
                },
            )),
        ));
        if cfg.mode == FxMode::Focus {
            let names: Vec<String> = FOCUS_PRESETS.iter().map(|s| s.to_string()).collect();
            let cur = FOCUS_PRESETS
                .iter()
                .position(|n| {
                    let mut a = focus_preset(n);
                    let mut b = cfg.focus.clone();
                    a.sort();
                    b.sort();
                    a == b
                })
                .unwrap_or(usize::MAX);
            body = body.child(ui::row(
                "強調するキー",
                Some(if cur == usize::MAX {
                    "カスタム (プレビューのキーをクリックで編集)"
                } else {
                    "プリセット"
                }),
                div().w(px(320.)).child(ui::segmented(
                    "fx-focus",
                    &names,
                    cur,
                    cx,
                    |this, i, cx| {
                        this.prefs.livefx.focus = focus_preset(FOCUS_PRESETS[i]);
                        this.prefs.save();
                        cx.notify();
                    },
                )),
            ));
        }
        if cfg.mode == FxMode::Audio {
            body = body.child(ui::row(
                "感度",
                Some("光が弱い/反応しない場合に上げてください"),
                div().child(ui::slider_value(
                    "fx-again",
                    cfg.audio_gain as f32,
                    10.,
                    400.,
                    5.,
                    "%",
                    cx,
                    |this, v, cx| {
                        this.prefs.livefx.audio_gain = v as u8;
                        this.prefs.save();
                        cx.notify();
                    },
                )),
            ));
        }
        if cfg.mode == FxMode::AppFocus {
            // 前面アプリ → プリセットの割り当て。
            let fg = foreground_app();
            let names: Vec<String> = FOCUS_PRESETS.iter().map(|s| s.to_string()).collect();
            let fg_label = fg.clone().unwrap_or_else(|| "(不明)".into());
            let cur_preset = fg
                .as_deref()
                .and_then(|exe| cfg.app_map.iter().find(|(m, _)| exe.contains(m.as_str())))
                .map(|(_, p)| p.clone());
            let sel = cur_preset
                .as_deref()
                .and_then(|p| FOCUS_PRESETS.iter().position(|n| *n == p))
                .unwrap_or(usize::MAX);
            body = body.child(ui::row(
                format!("前面アプリ: {fg_label}").as_str(),
                Some("プリセットを選ぶとこのアプリの強調キーとして登録します"),
                div().w(px(320.)).child(ui::segmented(
                    "fx-app-sel",
                    &names,
                    sel,
                    cx,
                    move |this, i, cx| {
                        if let Some(exe) = foreground_app() {
                            let preset = FOCUS_PRESETS[i].to_string();
                            let map = &mut this.prefs.livefx.app_map;
                            if let Some(e) = map.iter_mut().find(|(m, _)| exe.contains(m.as_str()))
                            {
                                e.1 = preset;
                            } else {
                                map.push((exe, preset));
                            }
                            this.prefs.save();
                        }
                        cx.notify();
                    },
                )),
            ));
            // 登録済み割り当て (削除可)。
            for (mi, (m, preset)) in cfg.app_map.iter().enumerate() {
                body = body.child(ui::row(
                    format!("…{m}").as_str(),
                    Some(preset.as_str()),
                    ui::button(
                        format!("fx-app-del-{mi}"),
                        "削除",
                        Some("trash-2"),
                        Btn::Ghost,
                        cx,
                        move |this, _, cx| {
                            this.prefs.livefx.app_map.remove(mi);
                            this.prefs.save();
                            cx.notify();
                        },
                    ),
                ));
            }
        }
        if cfg.mode == FxMode::Heat {
            let top = self.fx.top_keys(&kc, 6);
            let top_txt = if top.is_empty() {
                "まだ打鍵がありません".to_string()
            } else {
                top.iter()
                    .map(|(k, n)| format!("{k} {n}"))
                    .collect::<Vec<_>>()
                    .join(" · ")
            };
            body = body.child(ui::row(
                format!("打鍵数 {}", self.fx.presses).as_str(),
                Some(&top_txt),
                ui::button(
                    "fx-heat-reset",
                    "リセット",
                    Some("rotate-ccw"),
                    Btn::Ghost,
                    cx,
                    |this, _, cx| {
                        this.fx.reset_heat();
                        cx.notify();
                    },
                ),
            ));
        }
        body = body.child(ui::row(
            "起動時に自動で開始",
            Some("アプリを起動してこのキーボードが見つかったら自動でライブを始めます (ゲーム前に開くだけ)"),
            ui::toggle("fx-auto", cfg.autostart, cx, |this, v, cx| {
                this.prefs.livefx.autostart = v;
                if v && this.prefs.livefx.device.is_none() {
                    this.prefs.livefx.device = this.device_id().map(|d| d.0);
                }
                this.prefs.save();
                cx.notify();
            }),
        ));
        let custom = ui::card_titled("カスタマイズ", "palette", None).child(body);

        div()
            .flex()
            .flex_col()
            .gap(px(theme::GAP))
            .child(main)
            .child(custom)
    }

    /// 色のクイック選択 (パレット + 任意色)。
    fn fx_swatches(
        &mut self,
        id: &str,
        cur: Rgb,
        field: fn(&mut crate::livefx::FxPrefs) -> &mut Rgb,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut row = div().flex().items_center().gap(px(6.));
        for hex in SWATCHES {
            let c = Rgb::hex(hex);
            row = row.child(
                div()
                    .id(ElementId::Name(format!("{id}-{hex:06x}").into()))
                    .cursor_pointer()
                    .child(ui::swatch(theme::rgb_of(c), 20., c == cur))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        *field(&mut this.prefs.livefx) = c;
                        this.prefs.save();
                        cx.notify();
                    })),
            );
        }
        let custom = !SWATCHES.iter().any(|h| Rgb::hex(*h) == cur);
        let title = "色を選ぶ".to_string();
        let pal = theme::pal();
        let face = if custom {
            ui::swatch(theme::rgb_of(cur), 20., true)
        } else {
            div()
                .size(px(20.))
                .rounded_full()
                .border_1()
                .border_color(pal.hair)
                .flex()
                .items_center()
                .justify_center()
                .child(ui::icon("plus", 12., pal.sub))
        };
        row.child(
            div()
                .id(ElementId::Name(format!("{id}-custom").into()))
                .cursor_pointer()
                .child(face)
                .on_click(cx.listener(move |this, _, w, cx| {
                    let cur = *field(&mut this.prefs.livefx);
                    overlay::pick_color(this, &title, cur, w, cx, move |this, c, _, cx| {
                        *field(&mut this.prefs.livefx) = c;
                        this.prefs.save();
                        cx.notify();
                    });
                })),
        )
    }
}
