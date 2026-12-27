//! G HUB 互換の電池残量エンドポイント。
//!
//! G HUB のエージェントはローカルに WebSocket (`ws://localhost:9010`, subprotocol `json`) を
//! 開いていて、Stream Deck の「GHub Battery」のような他社プラグインはそこから残量を読む。
//! G HUB を入れない/止めた環境では誰も答えないので、**G HUB が動いていない間だけ**
//! Device HUB が同じ形で答える (プラグイン側の変更は不要)。
//!
//! 実装しているのは読み取りだけ:
//!
//! | 要求 | 応答 |
//! |---|---|
//! | `GET /devices/list` | `payload.deviceInfos[]` (`id`, `displayName`, `capabilities.hasBatteryStatus` …) |
//! | `GET /battery/<id>/state` | `payload` = `{deviceId, percentage, charging, fullyCharged}`。不在なら payload 無し |
//! | `SUBSCRIBE /battery/state/changed` | 受理。以後、変化のたびに同じ path で `BROADCAST` |
//! | `SUBSCRIBE /devices/state/changed` | 受理。一覧が変わったら `BROADCAST` |
//! | それ以外 | `result.code = NO_SUCH_PATH` |
//!
//! 安全のため loopback だけで待ち受け、`Origin` が無いか `file://` の接続だけ受ける
//! (WebSocket には CORS が無く、放っておくと任意の Web ページから読めてしまう)。

use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::http::{HeaderValue, StatusCode};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Error, Message, WebSocket};

/// G HUB エージェントのポート。
pub const PORT: u16 = 9010;
/// 同時接続の上限 (プラグイン数個ぶんで十分)。
const MAX_CLIENTS: usize = 16;
/// 変化の配信・停止の確認間隔。
const TICK: Duration = Duration::from_millis(250);
/// G HUB の起動確認とポートの開閉の間隔。
const SUPERVISE: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Mouse,
    Keyboard,
    Other,
}

/// 公開する 1 台ぶんの残量 (アプリが渡す)。
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub vendor: String,
    pub name: String,
    pub kind: Kind,
    pub pid: u16,
    /// G HUB が元々扱う Logitech 製品か (一覧の先頭に並べる)。
    pub logitech: bool,
    pub wireless: bool,
    pub asleep: bool,
    pub percent: u8,
    pub charging: bool,
}

/// 一覧に載せる 1 台。一度見えたデバイスは、外されても `present=false` で残す。
#[derive(Clone, Debug, PartialEq)]
struct Entry {
    id: String,
    r: Reading,
    present: bool,
}

/// いまの待ち受け状態 (設定画面の表示用)。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Off,
    /// 残量の分かるデバイスを待っている。
    NoDevice,
    Serving,
    /// 本物の G HUB が動いているので任せている。
    GhubRunning,
    /// G HUB 以外がポートを使っている。
    PortBusy,
}

impl Status {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Status::NoDevice,
            2 => Status::Serving,
            3 => Status::GhubRunning,
            4 => Status::PortBusy,
            _ => Status::Off,
        }
    }
}

#[derive(Default)]
struct Shared {
    entries: Mutex<Vec<Entry>>,
    enabled: AtomicBool,
    status: AtomicU8,
    clients: AtomicUsize,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// アプリが持つ窓口。落とすと待ち受けも終わる。
pub struct Bridge {
    shared: Arc<Shared>,
    quit: Arc<AtomicBool>,
}

impl Bridge {
    /// 監視スレッドを起動する (`enabled=false` ならポートは開かない)。
    pub fn start(enabled: bool) -> Self {
        Self::start_on(enabled, PORT)
    }

    /// ポートを指定して起動 (診断・テスト用)。
    pub fn start_on(enabled: bool, port: u16) -> Self {
        let b = Self {
            shared: Arc::new(Shared::default()),
            quit: Arc::new(AtomicBool::new(false)),
        };
        b.set_enabled(enabled);
        let (shared, quit) = (b.shared.clone(), b.quit.clone());
        let _ = std::thread::Builder::new()
            .name("devhub-ghub".into())
            .spawn(move || supervise(&shared, &quit, port));
        b
    }

    pub fn set_enabled(&self, on: bool) {
        self.shared.enabled.store(on, Ordering::Release);
    }

    pub fn status(&self) -> Status {
        Status::from_u8(self.shared.status.load(Ordering::Acquire))
    }

    /// 接続中のプラグイン数。
    pub fn clients(&self) -> usize {
        self.shared.clients.load(Ordering::Acquire)
    }

    /// 最新の残量を渡す。変化があれば接続中のプラグインへ配信される。
    pub fn update(&self, live: &[Reading]) {
        let mut cur = lock(&self.shared.entries);
        let next = merge(&cur, live);
        if *cur != next {
            *cur = next;
        }
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::Release);
    }
}

// ==================================================================== 一覧

/// G HUB と同じ見た目の ID。プラグインは選んだ ID を設定に保存するので、
/// 起動順ではなく製品名から決める (再起動しても変わらない)。
fn device_id(r: &Reading) -> String {
    let mut h: u32 = 0x811c_9dc5;
    for b in r.vendor.bytes().chain([0]).chain(r.name.bytes()) {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    format!("dev{h:08x}")
}

/// 前回の一覧に今の値を重ねる。
///
/// 同じ製品は 1 台にまとめる: 無線マウスを充電ケーブルで挿すと「受信機側」と「有線側」の
/// 2 つに見えるが、使う人には 1 台で、G HUB もそう扱う。応答している方 → 有線の順で採る。
fn merge(prev: &[Entry], live: &[Reading]) -> Vec<Entry> {
    let mut out: Vec<Entry> = prev
        .iter()
        .map(|e| Entry {
            present: false,
            ..e.clone()
        })
        .collect();
    let rank = |r: &Reading| (!r.asleep, !r.wireless);
    for r in live {
        let id = device_id(r);
        match out.iter_mut().find(|e| e.id == id) {
            Some(e) if e.present && rank(&e.r) >= rank(r) => {}
            Some(e) => {
                e.r = r.clone();
                e.present = true;
            }
            None => out.push(Entry {
                id,
                r: r.clone(),
                present: true,
            }),
        }
    }
    // 未設定のボタンは先頭のデバイスを使う — Logitech を先頭にする。
    out.sort_by_key(|e| !e.r.logitech);
    out
}

/// 要求された ID のデバイス。
///
/// 本物の G HUB が振った ID (`dev00000001` 等) がボタンに保存されていることがある。
/// Logitech が 1 台だけなら取り違えようがないので、その 1 台として答える。
fn resolve<'a>(entries: &'a [Entry], id: &str) -> Option<&'a Entry> {
    if let Some(e) = entries.iter().find(|e| e.id == id) {
        return Some(e);
    }
    let mut lg = entries.iter().filter(|e| e.r.logitech);
    match (lg.next(), lg.next()) {
        (Some(e), None) => Some(e),
        _ => None,
    }
}

// ==================================================================== 応答

fn frame(msg_id: &Value, verb: &str, path: &str, code: &str, payload: Option<Value>) -> Value {
    let mut v = json!({
        "msgId": msg_id,
        "verb": verb,
        "path": path,
        "origin": "backend",
        "result": { "code": code, "what": "" },
    });
    if let Some(p) = payload {
        v["payload"] = p;
    }
    v
}

fn list_payload(entries: &[Entry]) -> Value {
    let infos: Vec<Value> = entries
        .iter()
        .map(|e| {
            json!({
                "id": e.id,
                "pid": e.r.pid,
                "deviceUnitId": u32::from_str_radix(&e.id[3..], 16).unwrap_or(0),
                "deviceType": match e.r.kind {
                    Kind::Mouse => "MOUSE",
                    Kind::Keyboard => "KEYBOARD",
                    Kind::Other => "UNKNOWN",
                },
                "displayName": e.r.name,
                "extendedDisplayName": e.r.name,
                "connectionType": if e.r.wireless { "WIRELESS" } else { "WIRED" },
                "state": if e.present { "ACTIVE" } else { "NOT_CONNECTED" },
                "capabilities": { "hasBatteryStatus": true },
            })
        })
        .collect();
    json!({ "deviceInfos": infos })
}

/// `as_id` = プラグインが知っている ID (別名で聞かれたらその ID のまま返す)。
fn battery_payload(e: &Entry, as_id: &str) -> Value {
    json!({
        "deviceId": as_id,
        "percentage": e.r.percent,
        "charging": e.r.charging,
        "fullyCharged": e.r.percent >= 100,
        "mileage": 0.0,
    })
}

fn battery_id(path: &str) -> Option<&str> {
    path.strip_prefix("/battery/")?
        .strip_suffix("/state")
        .filter(|s| !s.is_empty() && !s.contains('/'))
}

/// 不在のデバイスへの応答。payload を付けない — プラグインは「スリープ」表示にする。
fn absent(msg_id: &Value, id: &str) -> Value {
    frame(
        msg_id,
        "GET",
        &format!("/battery/{id}/state"),
        "NO_SUCH_PATH",
        None,
    )
}

/// 1 接続の状態。
#[derive(Default)]
struct Client {
    battery: bool,
    devices: bool,
    /// この接続が別名 (G HUB 時代の ID) で聞いてきたもの。配信も同じ ID で送る。
    aliases: BTreeSet<String>,
    /// 最後に見た一覧 (差分の配信用)。
    seen: Vec<Entry>,
}

impl Client {
    fn request(&mut self, text: &str, entries: &[Entry]) -> Option<Value> {
        let q: Value = serde_json::from_str(text).ok()?;
        let path = q["path"].as_str()?;
        let verb = q["verb"].as_str().unwrap_or("GET");
        let msg_id = q.get("msgId").cloned().unwrap_or_else(|| json!(""));
        Some(match (verb, path) {
            ("GET", "/devices/list") => {
                frame(&msg_id, verb, path, "SUCCESS", Some(list_payload(entries)))
            }
            ("SUBSCRIBE", "/battery/state/changed") => {
                self.battery = true;
                frame(&msg_id, verb, path, "SUCCESS", None)
            }
            ("SUBSCRIBE", "/devices/state/changed") => {
                self.devices = true;
                frame(&msg_id, verb, path, "SUCCESS", None)
            }
            ("GET", p) if battery_id(p).is_some() => {
                let id = battery_id(p).unwrap_or_default();
                match resolve(entries, id) {
                    Some(e) => {
                        if e.id != id && self.aliases.len() < 32 {
                            self.aliases.insert(id.to_string());
                        }
                        if e.present {
                            let body = battery_payload(e, id);
                            frame(&msg_id, verb, p, "SUCCESS", Some(body))
                        } else {
                            absent(&msg_id, id)
                        }
                    }
                    None => absent(&msg_id, id),
                }
            }
            _ => frame(&msg_id, verb, path, "NO_SUCH_PATH", None),
        })
    }

    /// 前回から変わったぶんの配信。
    fn changes(&mut self, entries: &[Entry]) -> Vec<Value> {
        if self.seen == entries {
            return vec![];
        }
        let none = json!("");
        let mut out = vec![];
        if self.battery {
            for e in entries {
                if self.seen.contains(e) {
                    continue;
                }
                let mut ids = vec![e.id.clone()];
                ids.extend(
                    self.aliases
                        .iter()
                        .filter(|a| resolve(entries, a).is_some_and(|x| x.id == e.id))
                        .cloned(),
                );
                for id in ids {
                    out.push(if e.present {
                        frame(
                            &none,
                            "BROADCAST",
                            "/battery/state/changed",
                            "SUCCESS",
                            Some(battery_payload(e, &id)),
                        )
                    } else {
                        absent(&none, &id)
                    });
                }
            }
        }
        let key = |v: &[Entry]| -> Vec<(String, bool)> {
            v.iter().map(|e| (e.id.clone(), e.present)).collect()
        };
        if self.devices && key(&self.seen) != key(entries) {
            out.push(frame(
                &none,
                "BROADCAST",
                "/devices/state/changed",
                "SUCCESS",
                None,
            ));
        }
        self.seen = entries.to_vec();
        out
    }
}

// ==================================================================== 待ち受け

fn supervise(shared: &Arc<Shared>, quit: &AtomicBool, port: u16) {
    let mut server: Option<Server> = None;
    while !quit.load(Ordering::Acquire) {
        let on = shared.enabled.load(Ordering::Acquire);
        let status = if !on {
            Status::Off
        } else if lock(&shared.entries).is_empty() {
            // 一覧が空のまま答えるとプラグインが先頭要素を読んで落ちる。揃うまで開かない。
            Status::NoDevice
        } else if ghub_running() {
            Status::GhubRunning
        } else {
            if server.is_none() {
                server = Server::bind(shared.clone(), port);
            }
            if server.is_some() {
                Status::Serving
            } else {
                Status::PortBusy
            }
        };
        if status != Status::Serving {
            server = None; // 接続ごと閉じてポートを空ける
        }
        shared.status.store(status as u8, Ordering::Release);
        // 切替にすぐ反応しつつ、G HUB の確認は数秒おき。
        let mut waited = Duration::ZERO;
        while waited < SUPERVISE
            && !quit.load(Ordering::Acquire)
            && shared.enabled.load(Ordering::Acquire) == on
            && (status != Status::NoDevice || lock(&shared.entries).is_empty())
        {
            std::thread::sleep(TICK);
            waited += TICK;
        }
    }
}

/// 待ち受け中のポート。落とすと接続も含めて閉じる。
struct Server {
    stop: Arc<AtomicBool>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl Server {
    fn bind(shared: Arc<Shared>, port: u16) -> Option<Self> {
        // Node.js の `localhost` は ::1 と 127.0.0.1 のどちらにもなり得る。
        let v4 = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).ok()?;
        let v6 = TcpListener::bind(SocketAddr::from((Ipv6Addr::LOCALHOST, port))).ok();
        let stop = Arc::new(AtomicBool::new(false));
        let threads = [Some(v4), v6]
            .into_iter()
            .flatten()
            .filter_map(|l| {
                l.set_nonblocking(true).ok()?;
                let (shared, stop) = (shared.clone(), stop.clone());
                std::thread::Builder::new()
                    .name("devhub-ghub-ws".into())
                    .spawn(move || accept_loop(&l, &shared, &stop))
                    .ok()
            })
            .collect();
        Some(Self { stop, threads })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

fn accept_loop(l: &TcpListener, shared: &Arc<Shared>, stop: &Arc<AtomicBool>) {
    while !stop.load(Ordering::Acquire) {
        let Ok((s, _)) = l.accept() else {
            std::thread::sleep(TICK);
            continue;
        };
        if shared.clients.fetch_add(1, Ordering::AcqRel) >= MAX_CLIENTS {
            shared.clients.fetch_sub(1, Ordering::AcqRel);
            continue;
        }
        let (sh, st) = (shared.clone(), stop.clone());
        let r = std::thread::Builder::new()
            .name("devhub-ghub-client".into())
            .spawn(move || {
                let _ = serve(s, &sh, &st);
                sh.clients.fetch_sub(1, Ordering::AcqRel);
            });
        if r.is_err() {
            shared.clients.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

/// 接続元の確認と subprotocol の返答 (`json` を返さないと Node の ws は切断する)。
#[allow(clippy::result_large_err)] // tungstenite の Callback が決めた型
fn handshake(req: &Request, mut res: Response) -> Result<Response, ErrorResponse> {
    let origin = req.headers().get("origin").map(HeaderValue::as_bytes);
    if !matches!(origin, None | Some(b"file://")) {
        let mut e = ErrorResponse::new(None);
        *e.status_mut() = StatusCode::FORBIDDEN;
        return Err(e);
    }
    let wants_json = req
        .headers()
        .get_all("sec-websocket-protocol")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|p| p.trim() == "json");
    if wants_json {
        res.headers_mut()
            .insert("sec-websocket-protocol", HeaderValue::from_static("json"));
    }
    Ok(res)
}

fn serve(s: TcpStream, shared: &Shared, stop: &AtomicBool) -> Option<()> {
    // Windows では accept したソケットが待ち受け側の非ブロッキング設定を引き継ぐ。
    s.set_nonblocking(false).ok()?;
    s.set_nodelay(true).ok();
    s.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    s.set_write_timeout(Some(Duration::from_secs(3))).ok()?;
    let cfg = WebSocketConfig::default()
        .max_message_size(Some(64 * 1024))
        .max_frame_size(Some(64 * 1024));
    let mut ws: WebSocket<TcpStream> =
        tungstenite::accept_hdr_with_config(s, handshake, Some(cfg)).ok()?;
    ws.get_ref().set_read_timeout(Some(TICK)).ok()?;
    let snapshot = || lock(&shared.entries).clone();
    let mut c = Client {
        seen: snapshot(),
        ..Default::default()
    };
    while !stop.load(Ordering::Acquire) {
        match ws.read() {
            Ok(Message::Text(t)) => {
                if let Some(v) = c.request(&t, &snapshot()) {
                    ws.send(Message::text(v.to_string())).ok()?;
                }
            }
            Ok(Message::Close(_)) => {
                let _ = ws.flush();
                return Some(());
            }
            Ok(_) => {}
            Err(Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return None,
        }
        for v in c.changes(&snapshot()) {
            ws.send(Message::text(v.to_string())).ok()?;
        }
    }
    // こちらの都合で閉じる (G HUB に譲る・OFF)。プラグインは 5 秒ごとに再接続してくる。
    let _ = ws.close(None);
    let _ = ws.flush();
    Some(())
}

// ==================================================================== G HUB の検出

/// 本物の G HUB エージェントが動いているか。
#[cfg(windows)]
fn ghub_running() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    // SAFETY: スナップショットのハンドルはこの関数内で閉じ、構造体は dwSize を入れて渡す。
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = false;
        let mut ok = Process32FirstW(snap, &mut e) != 0;
        while ok && !found {
            let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            found =
                String::from_utf16_lossy(&e.szExeFile[..n]).eq_ignore_ascii_case("lghub_agent.exe");
            ok = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
        found
    }
}

#[cfg(not(windows))]
fn ghub_running() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    use tungstenite::client::IntoClientRequest;
    use tungstenite::handshake::client::Response as ClientResponse;

    fn sl2(wireless: bool, percent: u8, charging: bool, asleep: bool) -> Reading {
        Reading {
            vendor: "Logitech".into(),
            name: "PRO X 2".into(),
            kind: Kind::Mouse,
            pid: if wireless { 0xC54D } else { 0xC09B },
            logitech: true,
            wireless,
            asleep,
            percent,
            charging,
        }
    }

    fn hts() -> Reading {
        Reading {
            vendor: "G-Wolves".into(),
            name: "HTS Plus Pro".into(),
            logitech: false,
            ..sl2(true, 55, false, false)
        }
    }

    #[test]
    fn cable_and_receiver_are_one_device() {
        let a = merge(&[], &[sl2(true, 80, false, false)]);
        // ケーブルを挿す: 受信機側は応答しなくなり、有線側が充電中を返す。
        let b = merge(
            &a,
            &[sl2(true, 80, false, true), sl2(false, 81, true, false)],
        );
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].id, a[0].id);
        assert!(b[0].r.charging && b[0].r.percent == 81);
        // 順番が逆でも同じ。
        let c = merge(
            &a,
            &[sl2(false, 81, true, false), sl2(true, 80, false, true)],
        );
        assert_eq!(b, c);
        // 全部外れても一覧には残る。
        let d = merge(&b, &[]);
        assert!(d.len() == 1 && !d[0].present);
    }

    #[test]
    fn logitech_first_and_ghub_ids_fall_back() {
        let e = merge(&[], &[hts(), sl2(true, 80, false, false)]);
        assert!(e[0].r.logitech);
        // G HUB 時代の ID は唯一の Logitech に読み替える。
        assert_eq!(resolve(&e, "dev00000001").unwrap().id, e[0].id);
        // 2 台あると決められない。
        let mut k = sl2(true, 50, false, false);
        k.name = "G915".into();
        let e2 = merge(&e, &[hts(), sl2(true, 80, false, false), k]);
        assert!(resolve(&e2, "dev00000001").is_none());
    }

    #[test]
    fn sleeping_device_keeps_the_last_level() {
        let e = merge(&[], &[sl2(true, 80, false, true)]);
        let v = Client::default()
            .request(r#"{"path":"/battery/x/state","verb":"GET"}"#, &e)
            .unwrap();
        assert_eq!(v["payload"]["percentage"], 80);
    }

    fn wait(b: &Bridge, s: Status) {
        let t = Instant::now();
        while b.status() != s {
            assert!(t.elapsed() < Duration::from_secs(5), "{:?}", b.status());
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn free_port() -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    }

    fn connect(
        port: u16,
        origin: &str,
    ) -> Result<(WebSocket<TcpStream>, ClientResponse), tungstenite::Error> {
        let mut r = format!("ws://localhost:{port}")
            .into_client_request()
            .unwrap();
        let h = r.headers_mut();
        h.insert("origin", origin.parse().unwrap());
        h.insert("sec-websocket-protocol", "json".parse().unwrap());
        let s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        tungstenite::client(r, s).map_err(|e| match e {
            tungstenite::HandshakeError::Failure(f) => f,
            _ => panic!("handshake interrupted"),
        })
    }

    fn recv(ws: &mut WebSocket<TcpStream>) -> Value {
        serde_json::from_str(ws.read().unwrap().to_text().unwrap()).unwrap()
    }

    fn ask(ws: &mut WebSocket<TcpStream>, verb: &str, path: &str) -> Value {
        ws.send(Message::text(
            json!({"verb": verb, "path": path, "msgId": "7"}).to_string(),
        ))
        .unwrap();
        recv(ws)
    }

    #[test]
    fn end_to_end() {
        let port = free_port();
        let b = Bridge::start_on(true, port);
        wait(&b, Status::NoDevice);
        b.update(&[sl2(true, 80, false, false)]);
        wait(&b, Status::Serving);

        // Web ページからの接続は断る。
        assert!(connect(port, "https://example.com").is_err());
        assert!(connect(port, "null").is_err());

        let (mut ws, res) = connect(port, "file://").unwrap();
        assert_eq!(res.headers()["sec-websocket-protocol"], "json");
        let l = ask(&mut ws, "GET", "/devices/list");
        assert_eq!(l["msgId"], "7");
        assert_eq!(l["payload"]["deviceInfos"][0]["displayName"], "PRO X 2");
        let id = l["payload"]["deviceInfos"][0]["id"]
            .as_str()
            .unwrap()
            .to_string();
        let s = ask(&mut ws, "SUBSCRIBE", "/battery/state/changed");
        assert_eq!(s["result"]["code"], "SUCCESS");
        // 保存済みの G HUB の ID で聞く → 同じ ID で返る。
        let old = ask(&mut ws, "GET", "/battery/dev00000001/state");
        assert_eq!(old["payload"]["deviceId"], "dev00000001");
        assert_eq!(old["payload"]["percentage"], 80);

        // 変化は本来の ID と、聞かれた ID の両方で届く。
        b.update(&[sl2(true, 79, true, false)]);
        let ids: BTreeSet<String> = (0..2)
            .map(|_| {
                let m = recv(&mut ws);
                assert_eq!(m["path"], "/battery/state/changed");
                assert_eq!(m["payload"]["percentage"], 79);
                assert_eq!(m["payload"]["charging"], true);
                m["payload"]["deviceId"].as_str().unwrap().to_string()
            })
            .collect();
        assert!(ids.contains(&id) && ids.contains("dev00000001"));

        // 外したら payload 無し (スリープ表示)。
        b.update(&[]);
        let gone = recv(&mut ws);
        assert_eq!(gone["path"], format!("/battery/{id}/state"));
        assert!(gone.get("payload").is_none());

        // OFF にすると接続もポートも閉じる。
        b.set_enabled(false);
        wait(&b, Status::Off);
        assert!(TcpListener::bind(("127.0.0.1", port)).is_ok());
    }

    #[test]
    fn busy_port_is_reported() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let b = Bridge::start_on(true, l.local_addr().unwrap().port());
        b.update(&[hts()]);
        wait(&b, Status::PortBusy);
    }
}
