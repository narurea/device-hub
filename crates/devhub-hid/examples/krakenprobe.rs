//! NZXT Kraken の読み取り専用診断。`cargo run -p devhub-hid --example krakenprobe`
//!
//! 見つかった HID インターフェースの一覧と、水温・回転数を 5 回表示する。
//! NZXT CAM は終了しておくこと。

fn main() {
    let api = devhub_hid::transport::open().expect("hidapi");
    for d in api.device_list().filter(|d| d.vendor_id() == 0x1E71) {
        println!(
            "{:04x}:{:04x} if={} up={:04X} u={:02X} {:?}",
            d.vendor_id(),
            d.product_id(),
            d.interface_number(),
            d.usage_page(),
            d.usage(),
            d.product_string()
        );
    }
    let hub = devhub_hid::connect().expect("hub");
    let list = hub.scan().expect("scan");
    let Some(info) = list
        .iter()
        .find(|d| d.driver == devhub_core::DriverKind::Kraken)
    else {
        eprintln!("対応する Kraken (1e71:3012) が見つかりません");
        std::process::exit(1);
    };
    let d = hub.driver(&info.id).expect("open");
    println!("{} FW {:?}", d.info().name, d.info().firmware);
    let specs = d.caps().sensors;
    for _ in 0..5 {
        match d.sensors() {
            Ok(v) => {
                let line: Vec<String> = specs
                    .iter()
                    .zip(v)
                    .map(|(s, v)| format!("{}{}: {}", s.group, s.label, s.kind.format(v)))
                    .collect();
                println!("{}", line.join(" / "));
            }
            Err(e) => println!("失敗: {e}"),
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}
