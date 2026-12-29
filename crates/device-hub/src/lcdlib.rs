//! 液晶に出した画像の履歴 (`%APPDATA%\DeviceHub\lcd\`、新しい順に 15 個)。
//!
//! 元のファイルが消えても切り替えられるように写しを持つ。名前は
//! `<最後に使った時刻 ms>-<中身のハッシュ>.<拡張子>` と、一覧用の `<ハッシュ>.thumb.png`。

use std::hash::{DefaultHasher, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub const KEEP: usize = 15;
const THUMB: u32 = 360;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub file: PathBuf,
    pub thumb: PathBuf,
    pub gif: bool,
    used: u128,
    hash: String,
}

/// 一覧 (描画のたびにフォルダを読まないための写し)。`None` = 読み直す。
static CACHE: Mutex<Option<Vec<Entry>>> = Mutex::new(None);

fn dir() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("DeviceHub").join("lcd"))
}

/// 新しい順。
pub fn recent() -> Vec<Entry> {
    let mut c = CACHE.lock().unwrap_or_else(|p| p.into_inner());
    c.get_or_insert_with(|| dir().map(|d| scan(&d)).unwrap_or_default())
        .clone()
}

/// このアプリで最後に選んだのが画像なら、その履歴 (水温の表示なら `None`)。
pub fn shown() -> Option<Entry> {
    let liquid = dir().is_some_and(|d| d.join(LIQUID).exists());
    recent().into_iter().next().filter(|_| !liquid)
}

/// 「水温の表示に戻した」という印。画像を出すと消える。
const LIQUID: &str = "liquid";

pub fn set_liquid() {
    if let Some(d) = dir() {
        let _ = std::fs::create_dir_all(&d).and_then(|_| std::fs::write(d.join(LIQUID), ""));
    }
}

/// 表示できた画像を履歴の先頭へ (同じ中身なら増やさない)。画像の縮小をするので UI スレッド以外で呼ぶ。
pub fn add(src: &Path) {
    let Some(d) = dir() else { return };
    let _ = add_to(&d, src);
    let _ = std::fs::remove_file(d.join(LIQUID));
    *CACHE.lock().unwrap_or_else(|p| p.into_inner()) = None;
}

fn scan(d: &Path) -> Vec<Entry> {
    let Ok(rd) = std::fs::read_dir(d) else {
        return vec![];
    };
    let mut v: Vec<Entry> = rd.flatten().filter_map(|e| parse(d, &e.path())).collect();
    v.sort_by_key(|e| std::cmp::Reverse(e.used));
    v
}

/// 自分が付けた名前のものだけを扱う (他のファイルには触らない)。
fn parse(d: &Path, file: &Path) -> Option<Entry> {
    let (used, hash) = file.file_stem()?.to_str()?.split_once('-')?;
    let ext = file.extension()?.to_str()?;
    let ours = hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit());
    (ours && matches!(ext, "png" | "jpg" | "jpeg" | "gif")).then_some(())?;
    Some(Entry {
        used: used.parse().ok()?,
        file: file.to_path_buf(),
        thumb: d.join(format!("{hash}.thumb.png")),
        gif: ext == "gif",
        hash: hash.to_string(),
    })
}

fn add_to(d: &Path, src: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(d)?;
    let bytes = std::fs::read(src)?;
    let mut h = DefaultHasher::new();
    h.write(&bytes);
    let hash = format!("{:016x}", h.finish());
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("png")
        .to_lowercase();
    let old = scan(d);
    // 時計が戻っても、いま使ったものが必ず先頭に来るようにする。
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |t| t.as_millis())
        .max(old.first().map_or(0, |e| e.used + 1));
    match old.iter().find(|e| e.hash == hash) {
        Some(e) => {
            let ext = e.file.extension().and_then(|x| x.to_str()).unwrap_or(&ext);
            std::fs::rename(&e.file, d.join(format!("{now}-{hash}.{ext}")))?;
        }
        None => {
            let thumb = image::load_from_memory(&bytes)
                .map_err(std::io::Error::other)?
                .resize_to_fill(THUMB, THUMB, image::imageops::FilterType::Triangle);
            thumb
                .save(d.join(format!("{hash}.thumb.png")))
                .map_err(std::io::Error::other)?;
            std::fs::write(d.join(format!("{now}-{hash}.{ext}")), &bytes)?;
        }
    }
    for e in scan(d).into_iter().skip(KEEP) {
        let _ = std::fs::remove_file(&e.file);
        let _ = std::fs::remove_file(&e.thumb);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_latest_fifteen_without_duplicates() {
        let root = std::env::temp_dir().join(format!("devhub-lcd-{}", std::process::id()));
        let (d, src) = (root.join("lib"), root.join("src"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("memo.png"), "人が置いたもの").unwrap();
        let pic = |i: u32| {
            let p = src.join(format!("{i}.PNG"));
            image::RgbImage::from_pixel(8, 4, image::Rgb([i as u8, 0, 0]))
                .save_with_format(&p, image::ImageFormat::Png)
                .unwrap();
            p
        };
        for i in 0..17 {
            add_to(&d, &pic(i)).unwrap();
        }
        let v = scan(&d);
        assert_eq!(v.len(), KEEP);
        assert!(v.iter().all(|e| e.thumb.exists() && !e.gif));
        // 履歴の中のものを使い直すと先頭へ動き、数は増えない。
        let last = v[KEEP - 1].clone();
        add_to(&d, &last.file).unwrap();
        let v = scan(&d);
        assert_eq!((v.len(), &v[0].hash), (KEEP, &last.hash));
        // 履歴 15 + 縮小版 15 + 自分が作っていない 1 個。
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), KEEP * 2 + 1);
        assert!(d.join("memo.png").exists());
        // 画像でないものは入れない。
        let bad = src.join("x.png");
        std::fs::write(&bad, "nope").unwrap();
        assert!(add_to(&d, &bad).is_err());
        assert_eq!(scan(&d).len(), KEEP);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
