//! アプリ設定 (見た目・動作・バックエンド)。

use crate::app::{PopItem, Shell};
use crate::theme;
use crate::ui::{self, Btn};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::sync::Arc;

impl Shell {
    pub fn page_settings(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = theme::pal();
        let light = theme::is_light();

        let mut accents = div().flex().gap(px(10.));
        for (i, (name, hx)) in theme::ACCENTS.iter().enumerate() {
            let on = theme::accent_index() as usize == i;
            accents = accents.child(
                div()
                    .id(SharedString::from(format!("accent-{i}")))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(4.))
                    .cursor_pointer()
                    .child(ui::swatch(theme::hex(*hx, 1.), 28., on))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(if on { p.fg } else { p.faint })
                            .child(*name),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        theme::set_accent(i as u8);
                        crate::app::clear_component_chrome(cx);
                        this.prefs.accent = i as u8;
                        this.prefs.save();
                        cx.notify();
                    })),
            );
        }

        let wall = self.prefs.wallpaper.clone();
        let look = ui::card_titled("見た目", "palette", None).child(
            ui::body()
                .pb(px(8.))
                .child(ui::row_first(
                    "テーマ",
                    None,
                    ui::segmented(
                        "theme",
                        &["ダーク".into(), "ライト".into()],
                        light as usize,
                        cx,
                        |this, i, cx| this.set_light(i == 1, cx),
                    )
                    .w(px(200.)),
                ))
                .child(ui::row("アクセントカラー", None, accents))
                .child(ui::row(
                    "フォント",
                    Some("Geist / IBM Plex Sans JP / Zen Maru Gothic は同梱。他は未インストール時にフォールバック"),
                    ui::select(
                        "font",
                        theme::FONT_OPTIONS
                            .iter()
                            .enumerate()
                            .map(|(i, o)| PopItem::new(o.1, i == theme::font_index()))
                            .collect(),
                        theme::FONT_OPTIONS[theme::font_index()].1,
                        300.,
                        cx,
                        |this, i, _w, cx| {
                            let id = theme::FONT_OPTIONS[i].0;
                            theme::set_font_id(id);
                            // Zen Maru 系を初めて選んだときここで登録する。
                            theme::install_fonts(cx);
                            this.prefs.font = id.into();
                            this.prefs.save();
                            cx.notify();
                        },
                    ),
                ))
                .child(
                    div().px(px(14.)).pb(px(12.)).child(
                        div()
                            .font(theme::ui_font())
                            .text_size(px(14.))
                            .text_color(p.sub)
                            .child("プレビュー: あいうえお ABC 1600 DPI / 8KHz"),
                    ),
                )
                .child(ui::row(
                    "Liquid Glass",
                    Some("サイドバーとダイアログに壁紙を透かします。オフにすると GPU 負荷がさらに下がります"),
                    ui::toggle("glass", theme::glass_on(), cx, |this, on, cx| {
                        theme::set_glass(on);
                        this.prefs.glass = on;
                        this.prefs.save();
                        cx.notify();
                    }),
                ))
                .child(ui::row(
                    "アニメーション",
                    None,
                    ui::toggle("motion", theme::motion_on(), cx, |this, on, cx| {
                        theme::set_motion(on);
                        this.prefs.motion = on;
                        this.prefs.save();
                        cx.notify();
                    }),
                ))
                .child(ui::row(
                    "壁紙",
                    Some(match &wall {
                        Some(w) => w.as_str(),
                        None => "オーロラ (自動生成)",
                    }),
                    div()
                        .flex()
                        .gap(px(6.))
                        .child(ui::button(
                            "wall-pick",
                            "画像を選ぶ",
                            Some("image"),
                            Btn::Glass,
                            cx,
                            |this, _, cx| {
                                if let Some(f) = rfd::FileDialog::new()
                                    .add_filter("画像", &["png", "jpg", "jpeg"])
                                    .pick_file()
                                {
                                    this.prefs.wallpaper = Some(f.display().to_string());
                                    this.prefs.save();
                                    cx.notify();
                                }
                            },
                        ))
                        .when(wall.is_some(), |d| {
                            d.child(ui::button(
                                "wall-reset",
                                "既定",
                                None,
                                Btn::Ghost,
                                cx,
                                |this, _, cx| {
                                    this.prefs.wallpaper = None;
                                    this.prefs.save();
                                    cx.notify();
                                },
                            ))
                        }),
                )),
        );

        let demo = self.hub.demo;
        let backend = ui::card_titled("デバイス接続", "usb", None).child(
            ui::body()
                .pb(px(8.))
                .child(ui::row_first(
                    "モード",
                    Some(if demo {
                        "デモデバイスを表示中 (実機には書き込みません)"
                    } else {
                        "接続された実機を使用中"
                    }),
                    ui::segmented(
                        "backend",
                        &["実機".into(), "デモ".into()],
                        demo as usize,
                        cx,
                        |this, i, cx| {
                            if i == 1 {
                                this.hub
                                    .switch_backend(Arc::new(devhub_core::demo::DemoHub::new()));
                            } else {
                                match devhub_hid::connect() {
                                    Ok(b) => this.hub.switch_backend(b),
                                    Err(e) => {
                                        this.toast(format!("HID を開けません: {e}"), true, cx)
                                    }
                                }
                            }
                            this.route = crate::app::Route::Settings;
                            cx.notify();
                        },
                    )
                    .w(px(200.)),
                ))
                .child(ui::row(
                    "再検索",
                    Some("2 秒ごとに自動で検索しています"),
                    ui::button(
                        "rescan2",
                        "今すぐ検索",
                        Some("refresh-cw"),
                        Btn::Glass,
                        cx,
                        |this, _, cx| {
                            this.hub.scan();
                            cx.notify();
                        },
                    ),
                )),
        );

        let fw = ui::card_titled("ファームウェア更新", "download", None).child(
            ui::body()
                .pb(px(8.))
                .child(ui::row_first(
                    "更新を確認する",
                    Some(
                        "起動時に公式の配布元を確認します (24 時間に 1 回まで・書き込みはしません)",
                    ),
                    ui::toggle("fw-check", self.prefs.fw_check, cx, |this, on, cx| {
                        this.prefs.fw_check = on;
                        this.prefs.save();
                        this.hub.fw_enabled = on;
                        cx.notify();
                    }),
                ))
                .child(ui::row(
                    "Windows 通知にも出す",
                    Some("新しいファームウェアが見つかったら通知センターにも表示"),
                    ui::toggle(
                        "fw-native",
                        self.prefs.fw_native_notify,
                        cx,
                        |this, on, cx| {
                            this.prefs.fw_native_notify = on;
                            this.prefs.save();
                            this.hub.fw_native = on;
                            cx.notify();
                        },
                    ),
                ))
                .child(ui::row(
                    "今すぐ確認",
                    Some("接続中のデバイス全部を確認します"),
                    ui::button(
                        "fw-now",
                        "確認",
                        Some("refresh-cw"),
                        Btn::Glass,
                        cx,
                        |this, _, cx| {
                            let n = this.hub.check_all_firmware(true);
                            let msg = if n == 0 {
                                "確認できるデバイスがありません (対応デバイスを開いてください)"
                                    .to_string()
                            } else {
                                format!("{n} 台のファームウェアを確認しています…")
                            };
                            this.toast(msg, false, cx);
                        },
                    ),
                )),
        );

        let tray_on = crate::resident::tray_active();
        let resident = ui::card_titled("常駐 (常時起動)", "power", None).child(
            ui::body()
                .pb(px(8.))
                .child(ui::row_first(
                    "Windows 起動時に自動で起動",
                    Some("ログイン時にタスクトレイへ常駐して起動します (窓は出しません)。G HUB の代わりに常時動かす想定"),
                    ui::toggle(
                        "autostart",
                        crate::resident::autostart_enabled(),
                        cx,
                        |this, on, cx| {
                            if let Err(e) = crate::resident::set_autostart(on) {
                                this.toast(e, true, cx);
                            }
                            cx.notify();
                        },
                    ),
                ))
                .child(ui::row(
                    "閉じてもタスクトレイに常駐",
                    Some(if tray_on {
                        "× で閉じても裏で動き続けます (自動プロファイル切替・電池監視を継続)。トレイのアイコンから開く/終了"
                    } else {
                        "タスクトレイを使えないため、× で閉じると終了します"
                    }),
                    ui::toggle(
                        "close-to-tray",
                        self.prefs.close_to_tray,
                        cx,
                        |this, on, cx| {
                            this.prefs.close_to_tray = on;
                            this.prefs.save();
                            crate::resident::set_close_to_tray(on);
                            if on {
                                crate::resident::start_tray();
                            }
                            cx.notify();
                        },
                    ),
                )),
        );

        let ghub_help = {
            use devhub_ghub::Status::*;
            match self.ghub.status() {
                Off => "オフ".to_string(),
                NoDevice => "残量の分かるデバイスを待っています".to_string(),
                Serving => match self.ghub.clients() {
                    0 => "待ち受け中 (プラグインの接続待ち)".to_string(),
                    n => format!("連携中 — {n} 件のプラグインが接続しています"),
                },
                GhubRunning => "G HUB が起動しているので G HUB に任せています".to_string(),
                PortBusy => "別のアプリがポート 9010 を使っているため連携できません".to_string(),
            }
        };
        let ghub = ui::card_titled("他のアプリとの連携", "plug", None).child(
            ui::body()
                .pb(px(8.))
                .child(ui::row_first(
                    "G HUB の代わりに電池残量を伝える",
                    Some("G HUB が起動していない間、Stream Deck の「GHub Battery」など G HUB から残量を読むプラグインに答えます。この PC の中だけで動きます"),
                    ui::toggle("ghub-bridge", self.prefs.ghub_bridge, cx, |this, on, cx| {
                        this.prefs.ghub_bridge = on;
                        this.prefs.save();
                        this.ghub.set_enabled(on);
                        cx.notify();
                    }),
                ))
                .child(ui::row("状態", Some(&ghub_help), div())),
        );

        let cur = env!("CARGO_PKG_VERSION");
        let busy = self.app_update_busy;
        let upd = self.app_update.clone();
        let mut update_body = ui::body()
            .pb(px(8.))
            .child(ui::row_first(
                "現在のバージョン",
                Some(match &upd {
                    Some(u) if u.newer => "新しいバージョンがあります",
                    Some(_) => "最新版です",
                    None => "GitHub (narurea/device-hub) の公開版と比べます",
                }),
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(ui::sub(format!("v{cur}")))
                    .child(ui::button(
                        "app-update-now",
                        if busy { "確認中…" } else { "更新を確認" },
                        Some("refresh-cw"),
                        Btn::Glass,
                        cx,
                        |this, _, cx| {
                            this.check_app_update(true, cx);
                            cx.notify();
                        },
                    )),
            ));
        if let Some(u) = upd.as_ref().filter(|u| u.newer) {
            let url = u.url.clone();
            let installable = u.asset.is_some();
            let dl = self
                .app_update_dl
                .as_ref()
                .map(|p| p.load(std::sync::atomic::Ordering::Relaxed));
            let help = u
                .notes
                .as_deref()
                .and_then(|n| n.lines().find(|l| !l.trim().is_empty()))
                .map(str::to_string)
                .unwrap_or_else(|| {
                    if u.from_release {
                        "Release ページからダウンロードできます".into()
                    } else {
                        "新しい版を準備中です。配布が始まると、ここから更新できます".into()
                    }
                });
            let label = match dl {
                Some(p) if p >= 100 => "再起動します…".to_string(),
                Some(p) => format!("ダウンロード中 {p}%"),
                None if installable => "更新して再起動".into(),
                None if u.from_release => "ダウンロードページを開く".into(),
                None => "変更履歴を開く".into(),
            };
            update_body = update_body.child(ui::row(
                &format!("新しいバージョン v{}", u.latest),
                Some(&help),
                ui::button(
                    "app-update-open",
                    &label,
                    Some("download"),
                    Btn::Primary,
                    cx,
                    move |this, _, cx| {
                        if installable {
                            this.install_app_update(cx);
                        } else {
                            cx.open_url(&url);
                        }
                    },
                ),
            ));
        }
        update_body = update_body.child(ui::row(
            "自動で確認する",
            Some("起動時と、常駐中は 24 時間ごとに確認します (新しい版は通知でお知らせ・押すまで入れ替えません)"),
            ui::toggle(
                "app-update-auto",
                self.prefs.app_update_check,
                cx,
                |this, on, cx| {
                    this.prefs.app_update_check = on;
                    this.prefs.save();
                    cx.notify();
                },
            ),
        ));
        let app_update = ui::card_titled("アプリの更新", "download", None).child(update_body);

        let about = ui::card_titled("このアプリについて", "info", None).child(
            ui::body()
                .pb(px(14.))
                .gap(px(6.))
                .pt(px(6.))
                .child(ui::sub(format!("Device Hub {}", env!("CARGO_PKG_VERSION"))))
                .child(ui::faint("mouse.fit / hub.xsyd.top / G HUB / MonsGeek の設定をブラウザ・公式アプリなしで行うための個人用ツール。GPUI + Liquid Glass。"))
                .child(ui::faint("新しいデバイスの追加方法: docs/ADD_DEVICE.md")),
        );

        div()
            .id("settings-scroll")
            .size_full()
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::PAGE_GAP))
                    .w_full()
                    .max_w(px(theme::PAGE_MAX))
                    .mx_auto()
                    .p(px(theme::PAGE_PAD))
                    .pt(px(theme::PAGE_TOP))
                    .pb(px(theme::PAGE_BOT))
                    .child(ui::title("アプリ設定"))
                    .child(ui::grid2(vec![
                        look.into_any_element(),
                        backend.into_any_element(),
                        fw.into_any_element(),
                        resident.into_any_element(),
                        ghub.into_any_element(),
                        app_update.into_any_element(),
                        about.into_any_element(),
                    ])),
            )
    }
}
