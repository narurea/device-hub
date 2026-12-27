//! 実機なしで G HUB 互換エンドポイントを開く (プラグインの動作確認用)。
//! `cargo run -p devhub-ghub --example fake [ポート]` — 5 秒ごとに残量が 1% 減り、充電中が切り替わる。

use devhub_ghub::{Bridge, Kind, Reading, PORT};

fn main() {
    let port = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(PORT);
    let b = Bridge::start_on(true, port);
    for n in 0u8.. {
        b.update(&[Reading {
            vendor: "Logitech".into(),
            name: "PRO X 2 (fake)".into(),
            kind: Kind::Mouse,
            pid: 0xC54D,
            logitech: true,
            wireless: true,
            asleep: false,
            percent: 80 - n % 60,
            charging: n % 2 == 1,
        }]);
        println!("{:?} clients={} n={n}", b.status(), b.clients());
        std::thread::sleep(std::time::Duration::from_secs(5));
    }
}
