//! アプリ本体の更新確認 (GitHub)。通信は devhub-update、ここは UI への配線だけ。
//!
//! - 自動: 起動直後と以後 24 時間ごと (常駐中も 2 秒ティックで期限を見る)。新しい版が
//!   見つかったらトースト + Windows 通知 (同じ版では 1 回だけ)。
//! - 手動: アプリ設定の「更新を確認」。結果を必ずトーストで返す。
//!
//! - 更新: 「更新して再起動」で exe を取得・検証 (`devhub_update::install`) して入れ替え、
//!   新しい exe を `--after-update <自分の pid>` 付きで起動して終了する。勝手には始めない。
//!   チェックサム付きの exe が公開されていない版では、配布ページを開くだけ。

use crate::app::Shell;
use devhub_update::install;
use gpui_kit::*;
use std::sync::atomic::AtomicU8;
use std::sync::Arc;
use std::time::Duration;

const AFTER_UPDATE_ARG: &str = "--after-update";

/// 自己更新で起動されたなら、更新前のプロセス ID。
fn previous_pid() -> Option<u32> {
    let mut a = std::env::args();
    a.find(|x| x == AFTER_UPDATE_ARG)?;
    a.next()?.parse().ok()
}

/// 自己更新直後の起動なら、前のプロセスの終了を待つ (main の先頭で呼ぶ)。
pub fn wait_for_previous() {
    if let Some(pid) = previous_pid() {
        install::wait_for_exit(pid, Duration::from_secs(15));
    }
}

/// 確認先のリポジトリ (公開) と既定ブランチ。
pub const REPO: &str = "narurea/device-hub";
pub const BRANCH: &str = "main";
/// 自動確認の間隔。
const EVERY_SECS: u64 = 24 * 60 * 60;

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl Shell {
    /// 更新を確認する。`manual` = ボタンから (間引きを飛ばし、結果を必ず知らせる)。
    pub fn check_app_update(&mut self, manual: bool, cx: &mut Context<Self>) {
        if self.app_update_busy {
            return;
        }
        let t = now();
        if !manual {
            if !self.prefs.app_update_check
                || t.saturating_sub(self.prefs.app_update_last) < EVERY_SECS
            {
                return;
            }
            self.prefs.app_update_last = t;
            self.prefs.save();
        }
        self.app_update_busy = true;
        let (tx, rx) = futures::channel::oneshot::channel();
        std::thread::spawn(move || {
            let r =
                devhub_update::check_app(REPO, BRANCH, env!("CARGO_PKG_VERSION")).map_err(|e| e.0);
            let _ = tx.send(r);
        });
        cx.spawn(async move |this: WeakEntity<Shell>, cx: &mut AsyncApp| {
            let res = rx.await.unwrap_or_else(|_| Err("確認が中断されました".into()));
            let _ = this.update(cx, |this, cx| {
                this.app_update_busy = false;
                match res {
                    Ok(u) => {
                        if u.newer {
                            this.toast(
                                format!("Device HUB の新しいバージョン v{} が公開されています", u.latest),
                                false,
                                cx,
                            );
                            if !manual && this.prefs.app_update_notified != u.latest {
                                this.prefs.app_update_notified = u.latest.clone();
                                this.prefs.save();
                                let _ = notify_rust::Notification::new()
                                    .summary("Device HUB")
                                    .body(&format!(
                                        "新しいバージョン v{} があります。アプリ設定 → アプリの更新から入れられます",
                                        u.latest
                                    ))
                                    .show();
                            }
                        } else if manual {
                            this.toast(
                                format!("最新版です (v{})", env!("CARGO_PKG_VERSION")),
                                false,
                                cx,
                            );
                        }
                        this.app_update = Some(u);
                    }
                    Err(e) => {
                        if manual {
                            this.toast(format!("更新を確認できませんでした: {e}"), true, cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 起動後のティック: 更新完了を知らせ、落ち着いたら古い exe を片付ける。
    pub(crate) fn after_update_tick(&mut self, ticks: u32, cx: &mut Context<Self>) {
        if ticks == 1 && previous_pid().is_some() {
            self.toast(
                format!(
                    "Device HUB を v{} に更新しました",
                    env!("CARGO_PKG_VERSION")
                ),
                false,
                cx,
            );
            cx.notify();
        }
        // 1 分動いたら新しい版は使えるとみなす (それまでは手で戻せるように残す)。
        if ticks == 30 {
            if let Ok(exe) = std::env::current_exe() {
                install::cleanup(&exe);
            }
        }
    }

    /// 「更新して再起動」。
    pub fn install_app_update(&mut self, cx: &mut Context<Self>) {
        if self.app_update_dl.is_some() {
            return;
        }
        let Some(asset) = self.app_update.as_ref().and_then(|u| u.asset.clone()) else {
            return;
        };
        let exe = match std::env::current_exe() {
            Ok(e) => e,
            Err(e) => {
                self.toast(format!("更新できません: {e}"), true, cx);
                return;
            }
        };
        let progress = Arc::new(AtomicU8::new(0));
        self.app_update_dl = Some(progress.clone());
        let (tx, mut rx) = futures::channel::oneshot::channel();
        let (path, p) = (exe.clone(), progress);
        std::thread::spawn(move || {
            let r = install::download(&asset, &install::staged(&path), &p).map_err(|e| e.0);
            let _ = tx.send(r);
        });
        cx.spawn(async move |this: WeakEntity<Shell>, cx: &mut AsyncApp| {
            let res = loop {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                match rx.try_recv() {
                    Ok(Some(r)) => break r,
                    Ok(None) => {}
                    Err(_) => break Err("ダウンロードが中断されました".into()),
                }
                // 進み具合の表示を更新する。
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            };
            let _ = this.update(cx, |this, cx| {
                this.app_update_dl = None;
                if let Err(e) = res.and_then(|()| this.swap_and_restart(&exe, cx)) {
                    this.toast(format!("更新できませんでした: {e}"), true, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 取得済みの exe に入れ替え、新しい方を起動して終了する。
    fn swap_and_restart(
        &mut self,
        exe: &std::path::Path,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        // 本体への書き込みやキャリブレーションの途中で落とさない。
        if self
            .hub
            .sessions
            .values()
            .any(|s| s.pending > 0 || s.running.is_some())
        {
            return Err("デバイスへの書き込み中です。終わってからもう一度押してください".into());
        }
        install::swap(exe).map_err(|e| e.0)?;
        let mut cmd = std::process::Command::new(exe);
        cmd.arg(AFTER_UPDATE_ARG)
            .arg(std::process::id().to_string());
        // トレイに入れたまま更新したなら、窓を出さずに戻る。
        #[cfg(windows)]
        if crate::resident::window_hidden(self.hwnd()) {
            cmd.arg(crate::resident::BACKGROUND_ARG);
        }
        if let Err(e) = cmd.spawn() {
            install::rollback(exe);
            return Err(format!("新しい版を起動できません (元に戻しました): {e}"));
        }
        crate::resident::remove_tray();
        cx.quit();
        Ok(())
    }
}
