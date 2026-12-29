//! Over a real connection to 127.0.0.1, as a phone would come in.
use super::*;
use crate::config::{Config, State};
use crate::params::*;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicU16, Ordering::Relaxed};
use std::sync::Arc;
use tungstenite::protocol::Role;
use tungstenite::{Message, WebSocket};

struct Rig {
    state: Arc<State>,
    port: u16,
}

type Ws = WebSocket<TcpStream>;

impl Rig {
    fn new() -> Self {
        static PORT: AtomicU16 = AtomicU16::new(48_100);
        // Another program may have the port; the next one will do.
        loop {
            let port = PORT.fetch_add(1, Relaxed);
            let state = State::new(Config { dashboard: Settings { on: true, port }, ..crate::demo::config(4, false) }, None);
            start(state.clone(), loopback);
            for _ in 0..100 {
                match state.remote.report() {
                    Report::Open(_) => return Self { state, port },
                    Report::Failed(_) => break,
                    _ => std::thread::sleep(Duration::from_millis(20)),
                }
            }
            state.edit(|c| c.dashboard.on = false);
        }
    }

    fn host(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    fn raw(&self, text: &str) -> String {
        let mut s = TcpStream::connect(self.host()).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(8))).unwrap();
        s.write_all(text.as_bytes()).unwrap();
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        String::from_utf8_lossy(&out).into()
    }

    fn get(&self, path: &str) -> String {
        self.raw(&format!("GET {path} HTTP/1.1\r\nHost: {}\r\n\r\n", self.host()))
    }

    fn pair_from(&self, origin: &str, code: &str) -> String {
        let body = format!("{{\"code\":\"{code}\",\"name\":\"<b>Phone</b>\"}}");
        self.raw(&format!("POST /pair HTTP/1.1\r\nHost: {}\r\nOrigin: {origin}\r\nContent-Length: {}\r\n\r\n{body}", self.host(), body.len()))
    }

    fn pair(&self, code: &str) -> String {
        self.pair_from(&format!("http://{}", self.host()), code)
    }

    fn token(&self) -> String {
        self.state.remote.offer();
        let r = self.pair(&self.state.remote.offered().unwrap().code);
        assert!(r.starts_with("HTTP/1.1 200") && r.contains("HttpOnly; SameSite=Strict"), "{r}");
        r.split("sir_dashboard=").nth(1).unwrap().split(';').next().unwrap().into()
    }

    fn knock(&self, token: &str, origin: &str) -> (TcpStream, String) {
        let mut s = TcpStream::connect(self.host()).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(8))).unwrap();
        write!(s, "GET /live HTTP/1.1\r\nHost: {}\r\nOrigin: {origin}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nCookie: a=b; sir_dashboard={token}\r\n\r\n", self.host()).unwrap();
        let mut head = Vec::new();
        let mut b = [0];
        while !head.ends_with(b"\r\n\r\n") && s.read(&mut b).unwrap_or(0) == 1 {
            head.push(b[0]);
        }
        (s, String::from_utf8_lossy(&head).into())
    }

    fn open(&self, token: &str) -> Ws {
        let (s, head) = self.knock(token, &format!("http://{}", self.host()));
        assert!(head.starts_with("HTTP/1.1 101") && head.contains("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="), "{head}");
        WebSocket::from_raw_socket(s, Role::Client, None)
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.state.edit(|c| c.dashboard.on = false);
    }
}

/// The next message of a kind, or `None` once the line is closed.
fn next(ws: &mut Ws, kind: &str) -> Option<Value> {
    loop {
        if let Message::Text(t) = ws.read().ok()? {
            let v: Value = serde_json::from_str(&t).unwrap();
            if v["t"] == kind {
                return Some(v);
            }
        }
    }
}

fn say(ws: &mut Ws, text: &str) {
    ws.send(Message::text(text)).unwrap();
}

/// Until the mixer has what the page asked for.
fn wait(what: &str, ok: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !ok() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn only_a_fresh_code_pairs_and_only_once() {
    let r = Rig::new();
    let remote = &r.state.remote;
    assert!(r.pair("000000").contains("closed"), "no code was asked for");
    remote.offer();
    let code = remote.offered().unwrap().code;
    assert!(r.pair(&code).starts_with("HTTP/1.1 200"));
    assert!(r.pair(&code).contains("closed"), "a code works once");
    remote.offer();
    let secret = remote.offered().unwrap().secret;
    assert!(r.pair(&code).contains("wrong"), "an old code stays dead");
    assert!(r.pair(&secret).starts_with("HTTP/1.1 200"), "the QR code's secret works too");
    remote.offer();
    let code = remote.offered().unwrap().code;
    remote.age_offer();
    assert!(remote.offered().is_none());
    assert!(r.pair(&code).contains("closed"), "too late");
    assert_eq!(remote.devices().len(), 2);
    assert_eq!(remote.devices()[0].0.name, "<b>Phone</b>");
}

#[test]
fn guessing_ends_the_code() {
    let r = Rig::new();
    r.state.remote.offer();
    let code = r.state.remote.offered().unwrap().code;
    for _ in 0..TRIES {
        assert!(r.pair("nope").contains("wrong"));
    }
    assert!(r.pair(&code).contains("closed"));
    assert!(r.state.remote.devices().is_empty());
}

#[test]
fn other_sites_and_strangers_stay_out() {
    let r = Rig::new();
    let token = r.token();
    let own = format!("http://{}", r.host());
    for (token, origin, want) in [(token.as_str(), "http://evil.example", "403"), (&token, "null", "403"), ("", &own, "401"), ("00ff", &own, "401")] {
        let head = r.knock(token, origin).1;
        assert!(head.starts_with(&format!("HTTP/1.1 {want}")), "{origin}: {head}");
    }
    r.state.remote.offer();
    let code = r.state.remote.offered().unwrap().code;
    assert!(r.pair_from("http://evil.example", &code).starts_with("HTTP/1.1 403"));
    assert!(r.state.remote.offered().is_some(), "that didn't even count as a try");
    // A name of somebody else's that points here, two names, and none.
    for head in ["Host: evil.example\r\n".to_string(), format!("Host: {0}\r\nHost: {0}\r\n", r.host()), String::new()] {
        let a = r.raw(&format!("GET / HTTP/1.1\r\n{head}\r\n"));
        assert!(a.starts_with("HTTP/1.1 40") && !a.contains("<html"), "{a}");
    }
}

#[test]
fn only_the_page_itself_is_served() {
    let r = Rig::new();
    for path in ["/", "/app.js", "/app.css", "/manifest.json", "/icon.png", "/text.ttf", "/icons.ttf"] {
        let a = r.get(path);
        assert!(a.starts_with("HTTP/1.1 200") && a.contains("frame-ancestors 'none'"), "{path}");
        // Nothing comes from the internet.
        if !path.ends_with("ttf") && !path.ends_with("png") {
            let body = a.split("\r\n\r\n").nth(1).unwrap();
            assert!(!body.contains("https://") && !body.contains("http://"), "{path}");
        }
    }
    for path in ["/../config.json", "/dashboard.json", "/%2e%2e/config.json", "/C:/Windows/win.ini", "//app.js"] {
        assert!(r.get(path).starts_with("HTTP/1.1 404"), "{path}");
    }
    assert!(r.raw(&format!("DELETE / HTTP/1.1\r\nHost: {}\r\n\r\n", r.host())).starts_with("HTTP/1.1 405"));
}

#[test]
fn changes_go_both_ways() {
    let r = Rig::new();
    let (mut a, mut b) = (r.open(&r.token()), r.open(&r.token()));
    for ws in [&mut a, &mut b] {
        assert_eq!(next(ws, "hello").unwrap()["themes"].as_array().unwrap().len(), 8);
        assert_eq!(next(ws, "state").unwrap()["channels"][0]["name"], "Game");
    }
    let get = |f: fn(&Config) -> f32| r.state.peek(f);
    say(&mut a, r#"{"t":"level","id":"c0","v":0.25}"#);
    assert_eq!(next(&mut b, "state").unwrap()["channels"][0]["f"]["v"], 0.25, "the other page hears of it");
    assert_eq!(get(|c| c.params.channels[0].strip.monitor.level), 0.25);
    // Out of range is brought back into it.
    say(&mut a, r#"{"t":"level","id":"master","v":40}"#);
    say(&mut a, r#"{"t":"mix","v":-9}"#);
    wait("clamped", || get(|c| c.params.master.level) == 1.0 && get(|c| c.params.chatmix) == -1.0);
    say(&mut a, r#"{"t":"mute","id":"mic","v":true}"#);
    say(&mut a, r#"{"t":"fx","id":"mic","k":"gate","v":true}"#);
    say(&mut a, r#"{"t":"noise","v":"Aggressive"}"#);
    say(&mut a, r#"{"t":"preset","id":"c0","kind":"Game","mine":false,"v":"Racing"}"#);
    say(&mut a, r#"{"t":"level","id":"s:c1","v":0.5}"#);
    say(&mut a, r#"{"t":"run","v":false}"#);
    wait("all done", || r.state.peek(|c| {
        let p = &c.params;
        p.mic.out.mute && p.mic.gate.on && p.mic.denoise == Denoise::PRESETS[3].1 && p.channels[0].strip.eq.preset == "Racing" && p.channels[1].strip.stream.level == 0.5 && !c.running
    }));
    // From the PC to the page.
    r.state.edit(|c| c.params.channels[2].name = "<img src=x>".into());
    let end = Instant::now() + Duration::from_secs(5);
    while next(&mut a, "state").unwrap()["channels"][2]["name"] != "<img src=x>" {
        assert!(Instant::now() < end);
    }
}

#[test]
fn a_viewer_sees_but_cannot_touch() {
    let r = Rig::new();
    let mut ws = r.open(&r.token());
    let id = r.state.remote.devices()[0].0.id.clone();
    next(&mut ws, "state").unwrap();
    r.state.remote.set_view_only(&id, true);
    assert_eq!(next(&mut ws, "you").unwrap()["view"], true);
    let before = r.state.get();
    say(&mut ws, r#"{"t":"level","id":"c0","v":0.01}"#);
    say(&mut ws, r#"{"t":"run","v":false}"#);
    // Its own pages are still its own.
    say(&mut ws, r#"{"t":"layout","v":{"pages":[]}}"#);
    wait("layout kept", || r.state.remote.devices()[0].0.layout.is_object());
    assert!(r.state.get() == before);
}

#[test]
fn a_removed_device_is_out_at_once() {
    let r = Rig::new();
    let token = r.token();
    let mut ws = r.open(&token);
    next(&mut ws, "state").unwrap();
    assert!(r.state.remote.devices()[0].1);
    r.state.remote.remove(&r.state.remote.devices()[0].0.id);
    assert!(next(&mut ws, "never").is_none());
    assert!(r.knock(&token, &format!("http://{}", r.host())).1.starts_with("HTTP/1.1 401"));
}

#[test]
fn turning_it_off_closes_everything() {
    let r = Rig::new();
    let mut ws = r.open(&r.token());
    next(&mut ws, "state").unwrap();
    r.state.edit(|c| c.dashboard.on = false);
    assert!(next(&mut ws, "never").is_none());
    wait("closed", || r.state.remote.report() == Report::Off && TcpStream::connect(r.host()).is_err());
}

#[test]
fn nonsense_ends_the_conversation_and_changes_nothing() {
    let r = Rig::new();
    let token = r.token();
    let before = r.state.get();
    let long = format!(r#"{{"t":"noise","v":"{}"}}"#, "x".repeat(2000));
    let huge = format!(r#"{{"t":"layout","v":{{"a":"{}"}}}}"#, "x".repeat(100_000));
    for text in ["", "hello", "[]", r#"{"t":"delete"}"#, r#"{"t":"level","id":"c0"}"#, r#"{"t":"level","id":"../x","v":1}"#, r#"{"t":"mute","id":"c0","v":true,"cmd":"calc"}"#, r#"{"t":"level","id":"c0","v":1e999}"#, r#"{"t":"layout","v":7}"#, &long, &huge] {
        let mut ws = r.open(&token);
        let _ = ws.send(Message::text(text));
        assert!(next(&mut ws, "never").is_none(), "{:.40}", text);
    }
    // Harmless, but nothing to do for: such a channel or preset isn't there.
    let mut ws = r.open(&token);
    for text in [r#"{"t":"level","id":"c99","v":0.1}"#, r#"{"t":"noise","v":"Loud"}"#, r#"{"t":"fx","id":"master","k":"gate","v":true}"#, r#"{"t":"preset","id":"mic","kind":"Game","mine":false,"v":"Racing"}"#] {
        say(&mut ws, text);
    }
    next(&mut ws, "m").unwrap();
    std::thread::sleep(Duration::from_millis(100));
    next(&mut ws, "m").unwrap();
    assert!(r.state.get() == before);
    // A flood.
    for _ in 0..2000 {
        if ws.send(Message::text(r#"{"t":"mix","v":0}"#)).is_err() {
            break;
        }
    }
    assert!(next(&mut ws, "never").is_none());
    // Requests that never end or say too much.
    assert!(r.raw(&format!("GET / HTTP/1.1\r\nHost: {}\r\nX: {}\r\n\r\n", r.host(), "y".repeat(20_000))).is_empty());
    assert!(r.raw(&format!("POST /pair HTTP/1.1\r\nHost: {0}\r\nOrigin: http://{0}\r\nContent-Length: 999999\r\n\r\n", r.host())).starts_with("HTTP/1.1 413"));
    assert!(r.get("/").starts_with("HTTP/1.1 200"), "still there for everyone else");
}

#[test]
fn many_pages_at_once_and_no_more_than_that() {
    let r = Rig::new();
    let token = r.token();
    let mut all: Vec<Ws> = (0..12).map(|_| r.open(&token)).collect();
    say(&mut all[0], r#"{"t":"level","id":"c0","v":0.33}"#);
    for ws in &mut all {
        while next(ws, "state").unwrap()["channels"][0]["f"]["v"] != 0.33 {}
    }
    // Idle connections don't add up without end.
    let idle: Vec<_> = (0..40).map(|_| TcpStream::connect(r.host()).unwrap()).collect();
    std::thread::sleep(Duration::from_millis(200));
    assert!(next(&mut all[5], "m").is_some());
    drop(idle);
    drop(all);
    wait("room again", || r.get("/").starts_with("HTTP/1.1 200"));
}

#[test]
fn the_file_holds_no_token_and_survives() {
    let dir = std::env::temp_dir().join(format!("sir-dashboard-{}", std::process::id()));
    let path = dir.join("dashboard.json");
    let _ = std::fs::remove_file(&path);
    let r = Remote::new(Some(path.clone()));
    r.offer();
    let token = r.pair(&r.offered().unwrap().code, "Tablet\n\u{7}").unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains(&token) && text.contains("Tablet"));
    let again = Remote::new(Some(path.clone()));
    let d = again.device_with(&token).unwrap();
    assert_eq!(d.name, "Tablet");
    again.rename(&d.id, "   ");
    assert_eq!(again.devices()[0].0.name, "New device");
    std::fs::write(&path, "{broken").unwrap();
    assert!(Remote::new(Some(path)).devices().is_empty());
    assert!(dir.join("dashboard.broken.json").exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn only_neighbours_in_a_private_network_count() {
    let p = |a: [u8; 4], prefix| Place { ip: a.into(), prefix };
    let home = p([192, 168, 1, 20], 24);
    assert!(home.neighbour([192, 168, 1, 77].into()));
    for other in [[192, 168, 2, 77], [10, 0, 0, 1], [8, 8, 8, 8], [127, 0, 0, 1]] {
        assert!(!home.neighbour(other.into()), "{other:?}");
    }
    assert!(!p([8, 8, 8, 8], 24).neighbour([8, 8, 8, 9].into()));
    assert!(!p([192, 168, 1, 20], 0).neighbour([8, 8, 8, 8].into()));
}

#[test]
fn new_devices_start_simple_and_older_ones_keep_what_they_had() {
    let file = std::env::temp_dir().join(format!("sir-audio-mode-test-{}.json", std::process::id()));
    // As 0.5.0 wrote it, for one that never changed its pages.
    std::fs::write(&file, r#"[{"id":"a","name":"Old phone","token":"x","view_only":false,"seen":1,"layout":null}]"#).unwrap();
    let r = Remote::new(Some(file.clone()));
    r.offer();
    r.pair(&r.offered().unwrap().code, "New phone").unwrap();
    let layouts = |r: &Remote| r.devices().into_iter().map(|d| d.0.layout).collect::<Vec<_>>();
    assert_eq!(layouts(&r), [Value::Null, serde_json::json!({ "mode": "basic" })]);
    assert_eq!(layouts(&Remote::new(Some(file.clone()))), layouts(&r));
    std::fs::remove_file(file).unwrap();
}
