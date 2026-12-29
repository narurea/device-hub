//! 本体から読み戻せない設定の控え (`%APPDATA%\DeviceHub\<name>` の JSON、機器ごとに 1 項目)。

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub(crate) fn file(name: &str) -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("DeviceHub").join(name))
}

fn read(file: &Path) -> Option<Value> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()?;
    v.is_object().then_some(v)
}

/// 無ければ `Null`。
pub(crate) fn load(file: &Path, id: &str) -> Value {
    read(file).map_or(Value::Null, |v| v[id].clone())
}

pub(crate) fn save(file: &Path, id: &str, value: Value) -> std::io::Result<()> {
    let mut all = read(file).unwrap_or_else(|| json!({}));
    all[id] = value;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&all)?)?;
    std::fs::rename(&tmp, file)
}
