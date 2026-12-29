//! devhub-core: Device HUB のコア (GUI 依存なし)。
//!
//! - `model` … デバイス設定のデータ型 (UI ↔ ドライバの共通言語, 契約 v2)
//! - `backend` … `HubBackend` / `DeviceDriver` トレイト (バックエンド契約)
//! - `cooling` … 簡易水冷のポンプ/ファンの出力表 (安全な下限つき)
//! - `keys` … HID usage ⇔ 名前の表
//! - `process` … 公式アプリが動いているかの確認
//! - `registry` … 既知デバイス対応表 + 物理レイアウト
//! - `demo` … 実機なしで全画面を動かすデモバックエンド (caps の書き方の見本)

pub mod backend;
pub mod cooling;
pub mod demo;
pub mod keys;
pub mod lamzu;
pub mod model;
pub mod peq;
pub mod process;
pub mod registry;

pub use backend::{DeviceDriver, HubBackend, HubError, HubEvent, HubResult};
pub use model::*;
