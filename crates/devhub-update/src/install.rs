//! アプリの自己更新: 新しい exe の取得・検証・入れ替え。
//!
//! 1. `download` … 実行中の exe の隣に取得し、サイズと SHA-256 を GitHub の公表値と照合する。
//! 2. `swap` … 実行中の exe を退避名に変えて、新しい exe をその場所に置く。
//!    Windows は実行中の exe を上書き・削除できないが、名前の変更はできる。
//! 3. 新しい exe を起動し、古いプロセスは終了する (呼び出し側)。
//! 4. `cleanup` … 新しい版がしばらく動いたら、退避しておいた古い exe を消す。
//!
//! 途中で失敗したら元の exe に戻す。照合が通らないファイルは置き換えに使わない。

use crate::UpdateError;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

/// これを超える配布物は異常とみなす。
const MAX_BYTES: u64 = 300 * 1024 * 1024;

/// 公開されている exe。
#[derive(Clone, Debug, PartialEq)]
pub struct Asset {
    pub url: String,
    pub size: u64,
    /// 小文字 16 進。
    pub sha256: String,
}

fn beside(exe: &Path, suffix: &str) -> PathBuf {
    let mut n = exe.file_name().unwrap_or_default().to_os_string();
    n.push(suffix);
    exe.with_file_name(n)
}

/// 取得した新しい exe の置き場所 (同じフォルダ = 名前の変更だけで入れ替えられる)。
pub fn staged(exe: &Path) -> PathBuf {
    beside(exe, ".devhub-new")
}

fn retired(exe: &Path) -> PathBuf {
    beside(exe, ".devhub-old")
}

/// `dest` へ取得して照合する。`progress` は 0..=100。失敗したら `dest` は残さない。
pub fn download(asset: &Asset, dest: &Path, progress: &AtomicU8) -> Result<(), UpdateError> {
    let r = fetch(asset, dest, progress);
    if r.is_err() {
        let _ = std::fs::remove_file(dest);
    }
    r
}

fn fetch(asset: &Asset, dest: &Path, progress: &AtomicU8) -> Result<(), UpdateError> {
    if asset.size == 0 || asset.size > MAX_BYTES {
        return Err(UpdateError("配布ファイルの大きさが不正です".into()));
    }
    // 書けない場所 (Program Files など) は通信の前に分かるようにする。
    let mut f = std::fs::File::create(dest).map_err(|e| {
        UpdateError(format!(
            "アプリのフォルダに書き込めません ({e})。別のフォルダへ移すと更新できます"
        ))
    })?;
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(30))
        .build();
    let res = agent
        .get(&asset.url)
        .set("User-Agent", crate::app::UA)
        .call()
        .map_err(|e| UpdateError(format!("ダウンロードできません: {e}")))?;
    let mut body = res.into_reader().take(asset.size + 1);
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut done = 0u64;
    loop {
        let n = body
            .read(&mut buf)
            .map_err(|e| UpdateError(format!("ダウンロードが途切れました: {e}")))?;
        if n == 0 {
            break;
        }
        f.write_all(&buf[..n])
            .map_err(|e| UpdateError(format!("保存できません: {e}")))?;
        hash.update(&buf[..n]);
        done += n as u64;
        progress.store((done * 99 / asset.size).min(99) as u8, Ordering::Relaxed);
    }
    f.sync_all()
        .map_err(|e| UpdateError(format!("保存できません: {e}")))?;
    drop(f);
    let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if done != asset.size || got != asset.sha256 {
        return Err(UpdateError(
            "ダウンロードしたファイルが公開されているものと一致しません".into(),
        ));
    }
    progress.store(100, Ordering::Relaxed);
    Ok(())
}

/// 実行中の `exe` を退避して、取得済みの新しい exe を同じ場所に置く。
pub fn swap(exe: &Path) -> Result<(), UpdateError> {
    let (new, old) = (staged(exe), retired(exe));
    if !new.is_file() {
        return Err(UpdateError("新しい exe がありません".into()));
    }
    let _ = std::fs::remove_file(&old);
    std::fs::rename(exe, &old)
        .map_err(|e| UpdateError(format!("今の exe を退避できません: {e}")))?;
    if let Err(e) = std::fs::rename(&new, exe) {
        let _ = std::fs::rename(&old, exe);
        return Err(UpdateError(format!("新しい exe を置けません: {e}")));
    }
    Ok(())
}

/// `swap` を取り消す (新しい exe を起動できなかったとき)。
pub fn rollback(exe: &Path) {
    let old = retired(exe);
    if old.is_file() && std::fs::remove_file(exe).is_ok() {
        let _ = std::fs::rename(old, exe);
    }
}

/// 更新で残ったファイルを消す。
pub fn cleanup(exe: &Path) {
    let _ = std::fs::remove_file(retired(exe));
    let _ = std::fs::remove_file(staged(exe));
}

/// プロセスの終了を待つ。終わった (または既にいない) なら true。
#[cfg(windows)]
pub fn wait_for_exit(pid: u32, timeout: Duration) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };
    // SAFETY: 開いたハンドルはこの関数内で閉じる。
    unsafe {
        let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if h.is_null() {
            return true;
        }
        let r = WaitForSingleObject(h, timeout.as_millis().min(60_000) as u32);
        CloseHandle(h);
        r == WAIT_OBJECT_0
    }
}

#[cfg(not(windows))]
pub fn wait_for_exit(_pid: u32, _timeout: Duration) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::process::{Child, Command, Stdio};

    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Self {
            let d = std::env::temp_dir().join(format!("devhub-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Self(d)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// `body` を 1 回だけ返す HTTP サーバー。
    fn serve(body: &'static [u8]) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/device-hub.exe", l.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut b = [0u8; 2048];
            let _ = s.read(&mut b);
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = s.write_all(body);
        });
        url
    }

    const BODY: &[u8] = b"new version";

    fn sha(b: &[u8]) -> String {
        Sha256::digest(b)
            .iter()
            .map(|x| format!("{x:02x}"))
            .collect()
    }

    #[test]
    fn download_verifies_before_keeping() {
        let d = Dir::new("dl");
        let dest = d.0.join("a.new");
        let p = AtomicU8::new(0);
        let ok = Asset {
            url: serve(BODY),
            size: BODY.len() as u64,
            sha256: sha(BODY),
        };
        download(&ok, &dest, &p).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), BODY);
        assert_eq!(p.load(Ordering::Relaxed), 100);

        // 中身が違う・大きさが違うものは残さない。
        for (sha256, size) in [
            ("0".repeat(64), BODY.len() as u64),
            (sha(BODY), BODY.len() as u64 - 1),
            (sha(BODY), BODY.len() as u64 + 1),
        ] {
            let bad = Asset {
                url: serve(BODY),
                size,
                sha256,
            };
            assert!(download(&bad, &dest, &p).is_err());
            assert!(!dest.exists());
        }
    }

    /// 子プロセスとして動き続けるだけ (下のテストが「実行中の exe」に使う)。
    #[test]
    #[ignore]
    fn sleeper() {
        std::thread::sleep(Duration::from_secs(20));
    }

    fn run_sleeper(exe: &Path) -> Child {
        let c = Command::new(exe)
            .args(["--ignored", "--exact", "install::tests::sleeper"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        c
    }

    /// 実行中の exe を本当に入れ替えられるか (Windows の CI でも走る)。
    #[test]
    fn swaps_a_running_exe() {
        let d = Dir::new("swap");
        let me = std::env::current_exe().unwrap();
        let exe = d.0.join("app.exe");
        std::fs::copy(&me, &exe).unwrap();
        let mut old = run_sleeper(&exe);

        // 新しい exe が無ければ何もしない。
        assert!(swap(&exe).is_err());
        assert!(exe.is_file());

        std::fs::copy(&me, staged(&exe)).unwrap();
        swap(&exe).unwrap();
        assert!(old.try_wait().unwrap().is_none(), "古い方は動き続ける");
        // 入れ替えた場所から起動でき、古い方の終了も待てる。
        let mut new = run_sleeper(&exe);
        assert!(new.try_wait().unwrap().is_none());
        if cfg!(windows) {
            assert!(!wait_for_exit(old.id(), Duration::from_millis(200)));
        }
        old.kill().unwrap();
        assert!(wait_for_exit(old.id(), Duration::from_secs(5)));
        old.wait().unwrap();
        cleanup(&exe);
        assert!(!retired(&exe).exists() && exe.is_file());
        new.kill().unwrap();
        new.wait().unwrap();
    }

    #[test]
    fn rollback_restores_the_old_exe() {
        let d = Dir::new("rb");
        let exe = d.0.join("app.exe");
        std::fs::write(&exe, "old").unwrap();
        std::fs::write(staged(&exe), "new").unwrap();
        swap(&exe).unwrap();
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "new");
        rollback(&exe);
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "old");
    }
}
