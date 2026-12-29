//! Over a real connection to 127.0.0.1, as a phone would come in.
use super::*;
use crate::cards::{Format, Key};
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
        Self::with(None)
    }

    fn with(file: Option<std::path::PathBuf>) -> Self {
        static PORT: AtomicU16 = AtomicU16::new(48_100);
        // Another program may have the port; the next one will do.
        loop {
            let port = PORT.fetch_add(1, Relaxed);
            let state = State::new(Config { dashboard: Settings { on: true, port }, ..crate::demo::config(4, false) }, file.clone());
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

/// The scripts share one page, where a second function of the same name would
/// silently replace the first.
#[test]
fn the_scripts_have_no_names_in_common() {
    let mut names: Vec<&str> = [include_str!("page/app.js"), include_str!("page/play.js"), include_str!("page/layouts.js"), include_str!("page/panel.js")]
        .into_iter()
        .flat_map(str::lines)
        .filter_map(|l| {
            let l = l.strip_prefix("async ").unwrap_or(l);
            let rest = ["function ", "const ", "let "].iter().find_map(|k| l.strip_prefix(k))?;
            rest.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').next().filter(|n| !n.is_empty())
        })
        .collect();
    assert!(names.len() > 100);
    names.sort();
    let twice: Vec<_> = names.windows(2).filter(|w| w[0] == w[1]).map(|w| w[0]).collect();
    assert!(twice.is_empty(), "{twice:?}");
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
    for path in ["/", "/app.js", "/play.js", "/layouts.js", "/app.css", "/manifest.json", "/icon.png", "/text.ttf", "/icons.ttf"] {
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

/// One of every command that changes something, and nothing else.
const ALL: [&str; 46] = [
    r#"{"t":"set","id":"c0","k":"boost","v":6}"#,
    r#"{"t":"set","id":"mic","k":"denoise.cleanup","v":true}"#,
    r#"{"t":"set","id":"app","k":"theme","v":"Midnight"}"#,
    r#"{"t":"set","id":"app","k":"tray.minimize","v":true}"#,
    r#"{"t":"band","id":"c1","n":3,"on":true,"kind":"HighShelf","freq":500,"gain":-4.5,"q":2}"#,
    r#"{"t":"set","id":"c1","k":"eq.bass","v":3}"#,
    r#"{"t":"save","id":"c1","v":" Mine\u0007 "}"#,
    r#"{"t":"name","id":"c0","v":"Shooters"}"#,
    r#"{"t":"icon","id":"c0","v":"cat"}"#,
    r#"{"t":"icon","id":"mic","v":"cat"}"#,
    r#"{"t":"color","id":"master","v":[1,2,3]}"#,
    r#"{"t":"color","id":"c0","v":[1,2,3]}"#,
    r#"{"t":"side","id":"c2","v":1}"#,
    r#"{"t":"app","exe":"SPOTIFY.exe","v":"c0"}"#,
    r#"{"t":"app","exe":"vlc.exe","v":null}"#,
    r#"{"t":"rest","v":"c2"}"#,
    r#"{"t":"device","k":"mic_out","v":null}"#,
    r#"{"t":"accent","v":[9,8,7]}"#,
    r#"{"t":"spot","x":2,"y":0}"#,
    r#"{"t":"screen","v":"two"}"#,
    r#"{"t":"show"}"#,
    r#"{"t":"autostart","v":true}"#,
    r#"{"t":"retake"}"#,
    r#"{"t":"copy","id":"c1"}"#,
    r#"{"t":"add"}"#,
    r#"{"t":"move","id":"c2","to":0}"#,
    r#"{"t":"remove","id":"c3"}"#,
    r#"{"t":"reset","id":"c0","k":"volume"}"#,
    r#"{"t":"reset","id":"app","k":"looks"}"#,
    r#"{"t":"forget","mic":false,"v":"Mine"}"#,
    r#"{"t":"unlearn"}"#,
    r#"{"t":"worn","id":"mic","v":12,"on":true}"#,
    r#"{"t":"sound","id":2,"k":"gain","v":-99}"#,
    r#"{"t":"sound","id":2,"k":"name","v":" Horn "}"#,
    r#"{"t":"sound","id":2,"k":"how","v":"Hold"}"#,
    r#"{"t":"twin","id":2}"#,
    r#"{"t":"board","v":"Party"}"#,
    r#"{"t":"route","id":1,"k":"mic","v":false}"#,
    r#"{"t":"shift","id":3,"board":11,"to":0}"#,
    r#"{"t":"drop","id":4}"#,
    r#"{"t":"boardmove","id":12,"to":0}"#,
    r#"{"t":"boarddrop","id":13}"#,
    r#"{"t":"newvoice","from":7}"#,
    r#"{"t":"voice","id":1000,"k":"pitch","v":99}"#,
    r#"{"t":"voice","id":1000,"k":"icon","v":"cat"}"#,
    r#"{"t":"voicedrop","id":1001}"#,
];

fn put(state: &State, text: &str) -> Result<(), &'static str> {
    protocol::apply(serde_json::from_str(text).unwrap_or_else(|e| panic!("{text} {e}")), state)
}

fn known(state: &State) {
    crate::demo::fill_status(state);
    state.status.lock().unwrap().screens = vec![("two".into(), "Screen 2".into())];
}

#[test]
fn every_setting_can_be_changed() {
    let state = crate::demo::state();
    known(&state);
    let has = |what: &str, f: &dyn Fn(&Config) -> bool| assert!(state.peek(|c| f(c)), "{what}");
    let before = state.peek(|c| c.params.channels.len());
    let ok = |i: std::ops::Range<usize>| ALL[i].iter().for_each(|t| assert_eq!(put(&state, t), Ok(()), "{t}"));
    ok(0..7);
    has("strip", &|c| c.params.channels[0].strip.boost_db == 6.0 && c.params.mic.denoise.cleanup);
    has("app", &|c| c.looks.theme == crate::looks::Theme::Midnight && c.minimize_to_tray);
    has("band", &|c| {
        let eq = &c.params.channels[1].strip.eq;
        eq.bands[3] == Band { on: true, kind: BandKind::HighShelf, freq: 500.0, gain: -4.5, q: 2.0 } && eq.bass == 3.0 && eq.preset == "Mine"
    });
    has("preset", &|c| c.presets.last().unwrap().name == "Mine" && c.presets.last().unwrap().eq == c.params.channels[1].strip.eq);
    ok(7..23);
    has("marks", &|c| {
        let p = &c.params;
        p.channels[0].name == "Shooters" && p.channels[0].icon == "cat" && p.channels[0].color == [1, 2, 3] && p.mic_mark.icon.as_deref() == Some("cat") && p.master_mark.color == Some([1, 2, 3]) && p.channels[2].side == Side::Right
    });
    has("apps", &|c| c.rules["spotify.exe"] == Some(0) && c.rules["vlc.exe"].is_none() && c.catch_all == Some(2) && c.devices.mic_out.is_none());
    has("pop-up", &|c| c.popup.spot == crate::config::Spot::At(2, 0) && c.popup.screen.as_deref() == Some("two") && c.looks.accent == Some([9, 8, 7]));
    assert!(matches!(state.asks.lock().unwrap()[..], [crate::config::Ask::ShowPopup, crate::config::Ask::Autostart(true)]));
    assert!(state.retake.load(std::sync::atomic::Ordering::Relaxed));
    ok(23..27);
    has("channels", &|c| c.params.channels.len() == before + 1 && c.params.channels[0].id == 2 && c.params.channel(3).is_none());
    ok(27..31);
    has("back", &|c| c.params.channel(0).unwrap().strip.boost_db == 0.0 && c.looks == Default::default() && c.presets.iter().all(|p| p.name != "Mine") && c.rules.is_empty());
}

#[test]
fn sounds_and_voices_can_be_changed() {
    let state = crate::demo::state();
    state.edit(crate::demo::play_things);
    assert_eq!(state.peek(|c| (c.sounds.boards[0].id, c.sounds.boards[1].id, c.sounds.boards[0].sounds[0].id)), (1, 11, 2));
    ALL[31..].iter().for_each(|t| assert_eq!(put(&state, t), Ok(()), "{t}"));
    state.peek(|c| {
        let b = &c.sounds;
        assert_eq!(b.boards.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), ["Music", "Sounds", "Memes", "Party"]);
        let s = b.sound(2).unwrap();
        assert_eq!((s.gain_db, s.name.as_str(), s.how), (-30.0, "Horn", crate::sounds::Play::Hold));
        assert!(b.boards[1].sounds.len() == 8 && b.sound(4).is_none() && !b.boards[1].to.mic && b.boards[2].sounds[0].id == 3);
        assert!(c.hotkeys.iter().all(|h| h.0 != crate::config::Action::Play(4)), "its shortcut went with it");
        assert_eq!(c.params.mic.worn, crate::disguises::Worn { on: true, id: 12 });
        let d = &c.params.disguises[0];
        assert!(c.params.disguises.len() == 1 && d.fx.pitch == 24.0 && d.icon == "cat");
    });
    let before = state.get();
    let import = |v: Value| serde_json::json!({ "t": "newvoice", "v": v }).to_string();
    for t in [
        r#"{"t":"worn","id":"mic","v":99,"on":true}"#, r#"{"t":"worn","id":"c0","v":1,"on":true}"#, r#"{"t":"worn","id":"v9","v":1,"on":true}"#,
        r#"{"t":"sound","id":999,"k":"gain","v":1}"#, r#"{"t":"sound","id":2,"k":"file","v":"../x"}"#, r#"{"t":"sound","id":2,"k":"how","v":"Loud"}"#, r#"{"t":"sound","id":2,"k":"icon","v":"nope"}"#, r#"{"t":"sound","id":2,"k":"name","v":"  "}"#, r#"{"t":"sound","id":2,"k":"gain","v":null}"#,
        r#"{"t":"shift","id":2,"board":99,"to":0}"#, r#"{"t":"twin","id":99}"#, r#"{"t":"drop","id":99}"#, r#"{"t":"board","id":99,"v":"x"}"#, r#"{"t":"boarddrop","id":99}"#, r#"{"t":"boardmove","id":99,"to":0}"#, r#"{"t":"route","id":1,"k":"v9","v":true}"#,
        r#"{"t":"voice","id":7,"k":"pitch","v":3}"#, r#"{"t":"voice","id":1000,"k":"fx","v":3}"#, r#"{"t":"voice","id":1000,"k":"id","v":3}"#, r#"{"t":"voicedrop","id":7}"#, r#"{"t":"newvoice","from":99}"#, r#"{"t":"newvoice","from":7,"v":{}}"#,
        &import(serde_json::json!({ "kind": "x" })), &import(serde_json::json!("SiR Audio voice")),
    ] {
        let _ = put(&state, t);
        assert!(state.get() == before, "{t}");
    }
    // A voice from a file stays within what the sliders can do.
    put(&state, &import(serde_json::json!({ "kind": "SiR Audio voice", "name": "Far\u{7} out", "icon": "cat", "color": [1, 2, 3], "fx": { "pitch": 1e9 } }))).unwrap();
    assert!(state.peek(|c| c.params.disguises[1].fx.pitch == 24.0 && c.params.disguises[1].name == "Far out"));
    let full = (0..99).find_map(|_| put(&state, r#"{"t":"newvoice"}"#).err()).unwrap();
    assert!(full.contains("room"));
    let full = (0..99).find_map(|_| put(&state, r#"{"t":"board","v":"B"}"#).err()).unwrap();
    assert!(full.contains("24"));
}

/// Holding ends when the finger, the page or the permission goes away.
#[test]
fn what_is_held_never_stays() {
    let r = Rig::new();
    r.state.edit(crate::demo::play_things);
    r.state.edit(|c| c.params.mic.worn = Default::default());
    let token = r.token();
    let worn = || r.state.peek(|c| c.params.mic.worn);
    let plain = worn();
    let on = crate::disguises::Worn { on: true, id: 12 };
    let press = r#"{"t":"press","k":"voice","id":12}"#;
    let mut a = r.open(&token);
    say(&mut a, press);
    wait("held", || worn() == on);
    say(&mut a, r#"{"t":"let","k":"voice","id":12}"#);
    wait("let go", || worn() == plain);
    // Still held as long as the page says so, and no longer.
    say(&mut a, press);
    for _ in 0..5 {
        std::thread::sleep(Duration::from_millis(400));
        say(&mut a, r#"{"t":"keep","k":"voice","id":12}"#);
        assert_eq!(worn(), on);
    }
    wait("silent page", || worn() == plain);
    // Two pages: the last one counts. One of them just vanishes.
    let mut b = r.open(&token);
    say(&mut a, press);
    wait("one", || worn() == on);
    say(&mut b, press);
    std::thread::sleep(Duration::from_millis(100));
    drop(a);
    for _ in 0..3 {
        say(&mut b, r#"{"t":"keep","k":"voice","id":12}"#);
        std::thread::sleep(Duration::from_millis(300));
    }
    assert_eq!(worn(), on);
    drop(b);
    wait("both gone", || worn() == plain);
    // Only looking from now on.
    let mut a = r.open(&token);
    say(&mut a, press);
    wait("held again", || worn() == on);
    let id = r.state.remote.devices()[0].0.id.clone();
    r.state.remote.set_view_only(&id, true);
    wait("view only", || worn() == plain);
    say(&mut a, press);
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(worn(), plain);
    // Without a mixer that runs, a sound says why it doesn't play.
    r.state.remote.set_view_only(&id, false);
    say(&mut a, r#"{"t":"press","k":"sound","id":2}"#);
    assert!(next(&mut a, "no").unwrap()["why"].as_str().unwrap().contains("mixer"));
}

#[test]
fn a_page_can_send_sounds_but_nothing_else() {
    let folder = std::env::temp_dir().join(format!("sir-upload-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let r = Rig::with(Some(folder.join("config.json")));
    let token = r.token();
    let wav = crate::sounds::starter_wav();
    let own = format!("http://{}", r.host());
    let send = |token: &str, origin: &str, name: &str, length: usize, body: &[u8]| {
        let mut s = TcpStream::connect(r.host()).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        write!(s, "POST /sound HTTP/1.1\r\nHost: {}\r\nOrigin: {origin}\r\nCookie: sir_dashboard={token}\r\nx-name: {name}\r\nx-board: 1\r\nContent-Length: {length}\r\n\r\n", r.host()).unwrap();
        let _ = s.write_all(body);
        if body.len() < length {
            let _ = s.shutdown(std::net::Shutdown::Write);
        }
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        String::from_utf8_lossy(&out).to_string()
    };
    let count = || r.state.peek(|c| c.sounds.sounds().count());
    let a = send(&token, &own, "..%2F..%5CMy%20h%C3%B6rn%00.wav", wav.len(), &wav);
    assert!(a.starts_with("HTTP/1.1 200") && a.contains("\"id\""), "{a}");
    r.state.peek(|c| {
        let s = c.sounds.sounds().next().unwrap();
        assert!(s.name.contains("My h\u{f6}rn") && !s.file.contains("..\\") && !s.file.contains('/'), "{} {}", s.name, s.file);
        assert!(folder.join("sounds").join(&s.file).is_file());
    });
    let junk: Vec<u8> = (0..50_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
    for (token, origin, name, length, body, want) in [
        (token.as_str(), "http://evil.example", "a.wav", wav.len(), &wav[..], "403"), ("", &own, "a.wav", wav.len(), &wav[..], "401"), (&token, &own, "a.wav", 0, &[][..], "400"),
        (&token, &own, "a.mp3", junk.len(), &junk[..], "400"), (&token, &own, "a.exe", junk.len(), &junk[..], "400"), (&token, &own, "a.wav", server::UPLOAD + 1, &[][..], "413"),
        (&token, &own, "a.wav", wav.len() + 5000, &wav[..], "400"), (&token, &own, "%zz", 5, b"12345", "400"),
    ] {
        let a = send(token, origin, name, length, body);
        assert!(a.starts_with(&format!("HTTP/1.1 {want}")), "{name} {length}: {a}");
    }
    r.state.remote.set_view_only(&r.state.remote.devices()[0].0.id, true);
    assert!(send(&token, &own, "a.wav", wav.len(), &wav).starts_with("HTTP/1.1 403"));
    assert_eq!(count(), 1);
    assert_eq!(std::fs::read_dir(folder.join("sounds")).unwrap().count(), 1, "nothing is left of the others");
    assert!(r.get("/").starts_with("HTTP/1.1 200"));
    drop(r);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_reset_keeps_volumes_and_switches() {
    let state = crate::demo::state();
    known(&state);
    state.edit(|c| {
        c.params.channels[0].strip = Strip { monitor: Fader { level: 0.2, mute: true }, stream: Fader { level: 0.3, mute: false }, boost_db: 5.0, ..Default::default() };
        c.params.channels[0].strip.compressor.on = true;
        c.params.channels[0].strip.compressor.amount = 0.9;
        c.params.mic.gain_db = 7.0;
        c.params.mic.gate.on = true;
        c.params.mic.out.level = 0.4;
    });
    put(&state, r#"{"t":"reset","id":"c0","k":"compressor"}"#).unwrap();
    state.peek(|c| assert!(c.params.channels[0].strip.compressor.on && c.params.channels[0].strip.compressor.amount == Strip::default().compressor.amount));
    put(&state, r#"{"t":"reset","id":"c0","k":"all"}"#).unwrap();
    put(&state, r#"{"t":"reset","id":"mic","k":"all"}"#).unwrap();
    state.peek(|c| {
        let s = &c.params.channels[0].strip;
        assert!(s.monitor == Fader { level: 0.2, mute: true } && s.stream.level == 0.3 && s.boost_db == 0.0 && !s.compressor.on);
        assert!(c.params.mic.gain_db == 7.0 && c.params.mic.out.level == 0.4 && c.params.mic.gate == Mic::default().gate);
    });
}

#[test]
fn what_is_unknown_or_out_of_range_changes_nothing() {
    let state = crate::demo::state();
    known(&state);
    // Brought into range.
    for t in [r#"{"t":"set","id":"c0","k":"boost","v":1e30}"#, r#"{"t":"set","id":"app","k":"popup.seconds","v":-5}"#, r#"{"t":"band","id":"c0","n":0,"on":true,"kind":"Peak","freq":1,"gain":99,"q":0}"#] {
        put(&state, t).unwrap();
    }
    state.peek(|c| {
        let b = c.params.channels[0].strip.eq.bands[0];
        assert!(c.params.channels[0].strip.boost_db == 12.0 && c.popup.seconds == 0.5 && (b.freq, b.gain, b.q) == (20.0, 18.0, 0.2));
    });
    let before = state.get();
    for t in [
        r#"{"t":"set","id":"c0","k":"no.such","v":1}"#, r#"{"t":"set","id":"c99","k":"boost","v":1}"#, r#"{"t":"set","id":"app","k":"boost","v":1}"#, r#"{"t":"set","id":"app","k":"theme","v":"Neon"}"#, r#"{"t":"set","id":"mic","k":"gate.on","v":"yes"}"#,
        r#"{"t":"set","id":"app","k":"dashboard","v":false}"#, r#"{"t":"set","id":"app","k":"cards.on","v":false}"#, r#"{"t":"set","id":"app","k":"port","v":1}"#,
        r#"{"t":"reset","id":"c0","k":"x"}"#, r#"{"t":"reset","id":"app","k":"all"}"#, r#"{"t":"reset","id":"c99","k":"all"}"#,
        r#"{"t":"band","id":"c0","n":10,"on":true,"kind":"Peak","freq":100,"gain":1,"q":1}"#, r#"{"t":"band","id":"app","n":0,"on":true,"kind":"Peak","freq":100,"gain":1,"q":1}"#,
        r#"{"t":"save","id":"app","v":"x"}"#, r#"{"t":"save","id":"c0","v":"\u0000 "}"#, r#"{"t":"name","id":"c0","v":"   "}"#, r#"{"t":"name","id":"mic","v":"x"}"#,
        r#"{"t":"icon","id":"c0","v":"../cat"}"#, r#"{"t":"icon","id":"c0","v":null}"#, r#"{"t":"color","id":"c0","v":null}"#, r#"{"t":"side","id":"c0","v":2}"#, r#"{"t":"side","id":"mic","v":1}"#,
        r#"{"t":"app","exe":"never-seen.exe","v":"c0"}"#, r#"{"t":"app","exe":"vlc.exe","v":"c99"}"#, r#"{"t":"app","exe":"vlc.exe","v":"mic"}"#, r#"{"t":"rest","v":"app"}"#,
        r#"{"t":"device","k":"output","v":null}"#, r#"{"t":"device","k":"output","v":"made-up"}"#, r#"{"t":"device","k":"mic","v":"made-up"}"#,
        r#"{"t":"spot","x":3,"y":0}"#, r#"{"t":"screen","v":"nine"}"#, r#"{"t":"copy","id":"mic"}"#, r#"{"t":"move","id":"c99","to":0}"#, r#"{"t":"remove","id":"c99"}"#, r#"{"t":"remove","id":"mic"}"#,
    ] {
        let _ = put(&state, t);
        assert!(state.get() == before, "{t}");
    }
    // A long name is cut, and channels have an end.
    put(&state, &format!(r#"{{"t":"name","id":"c0","v":"{}"}}"#, "ü".repeat(60))).unwrap();
    assert_eq!(state.peek(|c| c.params.channels[0].name.chars().count()), 32);
    let refused = (0..60).find_map(|_| put(&state, r#"{"t":"add"}"#).err()).unwrap();
    assert!(refused.contains("48") && state.peek(|c| c.params.channels.len()) == 48);
}

/// Picking the same device twice would make it howl or go silent.
#[test]
fn a_device_that_would_silence_the_mixer_is_refused() {
    let state = crate::demo::state();
    known(&state);
    let id = state.edit(|c| {
        c.cards.on = false;
        c.devices.stream_out.as_ref().map(|d| d.id.clone())
    });
    let (Some(id), None) = (id, state.peek(|c| c.device_problem(false))) else { panic!("the demo should have a stream device and no problem") };
    let before = state.get();
    let text = serde_json::json!({ "t": "device", "k": "output", "v": id }).to_string();
    assert!(!put(&state, &text).unwrap_err().is_empty());
    assert!(state.get() == before);
}

#[test]
fn settings_arrive_when_they_change_and_only_then() {
    let r = Rig::new();
    let mut a = r.open(&r.token());
    next(&mut a, "state").unwrap();
    let mut first = std::collections::HashMap::new();
    while !["app", "mic", "c0", "c1"].iter().all(|id| first.contains_key(*id)) {
        let p = next(&mut a, "part").unwrap();
        first.insert(p["id"].as_str().unwrap().to_string(), p["v"].clone());
    }
    assert!(first["c0"]["bands"].as_array().unwrap().len() == 10 && first["app"]["theme"] == "Charcoal");
    r.state.edit(|c| c.params.mic.compressor.amount = 0.123);
    loop {
        let p = next(&mut a, "part").unwrap();
        if p["id"] == "mic" {
            assert_eq!(p["v"]["compressor.amount"], 0.123);
            break;
        }
        assert!(!p["id"].as_str().unwrap().starts_with('c') || !first.contains_key(p["id"].as_str().unwrap()), "{} came again", p["id"]);
    }
    // Why something didn't work.
    r.state.edit(|c| while c.params.add_channel().is_some() {});
    say(&mut a, r#"{"t":"add"}"#);
    assert!(next(&mut a, "no").unwrap()["why"].as_str().unwrap().contains("48"));
}

#[test]
fn a_viewer_sees_but_cannot_touch() {
    let r = Rig::new();
    r.state.edit(crate::demo::play_things);
    let mut ws = r.open(&r.token());
    let id = r.state.remote.devices()[0].0.id.clone();
    next(&mut ws, "state").unwrap();
    r.state.remote.set_view_only(&id, true);
    assert_eq!(next(&mut ws, "you").unwrap()["view"], true);
    let before = r.state.get();
    say(&mut ws, r#"{"t":"level","id":"c0","v":0.01}"#);
    say(&mut ws, r#"{"t":"run","v":false}"#);
    ALL.iter().for_each(|t| say(&mut ws, t));
    say(&mut ws, r#"{"t":"savelayout","v":"Mine","page":{}}"#);
    // Its own pages are still its own.
    say(&mut ws, r#"{"t":"layout","v":{"pages":[]}}"#);
    wait("layout kept", || r.state.remote.devices()[0].0.layout.is_object());
    assert!(r.state.get() == before);
    assert!(r.state.asks.lock().unwrap().is_empty() && !r.state.retake.load(std::sync::atomic::Ordering::Relaxed));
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
    for text in ["", "hello", "[]", r#"{"t":"delete"}"#, r#"{"t":"level","id":"c0"}"#, r#"{"t":"level","id":"../x","v":1}"#, r#"{"t":"mute","id":"c0","v":true,"cmd":"calc"}"#, r#"{"t":"level","id":"c0","v":1e999}"#, r#"{"t":"layout","v":7}"#, r#"{"t":"set","id":"c0","k":"boost"}"#, r#"{"t":"set","id":"home","k":"boost","v":1}"#, r#"{"t":"band","id":"c0","n":-1,"on":true,"kind":"Peak","freq":1,"gain":1,"q":1}"#, r#"{"t":"device","k":"driver","v":"x"}"#, r#"{"t":"spot","x":-1,"y":0}"#, r#"{"t":"color","id":"c0","v":[1,2,999]}"#, r#"{"t":"show","v":1}"#, &long, &huge] {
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

#[test]
fn layouts_are_kept_for_every_device() {
    let state = crate::demo::state();
    let ok = |t: &str| assert_eq!(put(&state, t), Ok(()), "{t}");
    ok(r#"{"t":"savelayout","v":"  Couch\u0007 ","page":{"tiles":[{"kind":"mute","of":"mic"}],"c":4}}"#);
    ok(r#"{"t":"savelayout","v":"Desk","page":{"tiles":[]}}"#);
    ok(r#"{"t":"savelayout","id":2,"v":"Desk at work"}"#);
    let names = || state.peek(|c| c.layouts.iter().map(|l| (l.id, l.name.clone())).collect::<Vec<_>>());
    assert_eq!(names(), [(1, "Couch".into()), (2, "Desk at work".into())]);
    let told = || state.remote.cache.lock().unwrap().look(&state).parts.into_iter().find(|p| p.0 == "layouts").unwrap().1;
    assert!(told().contains("Desk at work"));
    let before = names();
    let large = format!(r#"{{"t":"savelayout","v":"Big","page":{{"a":"{}"}}}}"#, "x".repeat(17_000));
    for t in [r#"{"t":"savelayout","v":"A"}"#, r#"{"t":"savelayout","v":" ","page":{}}"#, r#"{"t":"savelayout","v":"A","page":[1]}"#, r#"{"t":"savelayout","id":1,"v":"A","page":{}}"#, r#"{"t":"savelayout","id":9,"v":"A"}"#, r#"{"t":"droplayout","id":9}"#, &large] {
        assert!(put(&state, t).is_err() && names() == before, "{}", &t[..t.len().min(80)]);
    }
    ok(r#"{"t":"droplayout","id":1}"#);
    while names().len() < MAX_SAVED {
        ok(r#"{"t":"savelayout","v":"More","page":{}}"#);
    }
    assert!(put(&state, r#"{"t":"savelayout","v":"More","page":{}}"#).unwrap_err().contains("most"));
    // From somewhere else, nothing is believed.
    let mut list: Vec<Saved> = (0..60).map(|i| Saved { id: i / 2, name: "\n".into(), page: serde_json::json!({}) }).collect();
    list[0].page = serde_json::json!("x".repeat(9));
    list[4].page = serde_json::json!({ "a": "x".repeat(20_000) });
    Saved::clean(&mut list);
    assert!(list.len() == MAX_SAVED && list.iter().all(|l| l.name == "Layout" && l.page.is_object()) && list.windows(2).all(|w| w[0].id < w[1].id));
}

#[test]
fn mics_quality_and_32_bands_from_the_page() {
    let state = crate::demo::state();
    known(&state);
    let ok = |t: &str| assert_eq!(put(&state, t), Ok(()), "{t}");
    ok(r#"{"t":"addmic","from":"own","changer":true}"#);
    ok(r#"{"t":"addmic","from":"sir","changer":false}"#);
    let (a, b) = state.peek(|c| (c.params.voices[0].id, c.params.voices[1].id));
    let say = |t: &str| put(&state, &t.replace("$a", &format!("v{a}")).replace("$b", &format!("v{b}")));
    for t in [
        r#"{"t":"feed","id":"$b","from":"$a","v":true}"#,
        r#"{"t":"feed","id":"$a","from":"d:Webcam (HD Camera)","v":true}"#,
        r#"{"t":"feedlevel","id":"$b","from":"$a","v":0.25}"#,
        r#"{"t":"feedmute","id":"$b","from":"sir","v":true}"#,
        r#"{"t":"feed","id":"$a","from":"own","v":false}"#,
        r#"{"t":"level","id":"$a","v":0.5}"#,
        r#"{"t":"mute","id":"s:$a","v":false}"#,
        r#"{"t":"fx","id":"$a","k":"gate","v":true}"#,
        r#"{"t":"set","id":"$a","k":"gain","v":3}"#,
        r#"{"t":"noise","id":"$a","v":"Light"}"#,
        r#"{"t":"name","id":"$a","v":"Robot"}"#,
        r#"{"t":"icon","id":"$a","v":"robot"}"#,
        r#"{"t":"color","id":"$a","v":[1,2,3]}"#,
        r#"{"t":"guide","id":"$a","v":false}"#,
        r#"{"t":"preset","id":"$a","kind":"Mic","mine":false,"v":"Flat"}"#,
        r#"{"t":"quality","k":"$a","v":[16,16000]}"#,
        r#"{"t":"quality","k":null,"v":[32,96000]}"#,
        r#"{"t":"mode","id":"c0","v":true}"#,
        r#"{"t":"gains","id":"c0","v":[[3,4.5],[4,99]]}"#,
        r#"{"t":"band","id":"c0","n":31,"on":true,"kind":"Peak","freq":16,"gain":1,"q":2}"#,
        r#"{"t":"move","id":"$b","to":0}"#,
    ] {
        assert_eq!(say(t), Ok(()), "{t}");
    }
    let c = state.get();
    let v = c.params.voice(a).unwrap();
    assert!(v.feeds.len() == 1 && matches!(&v.feeds[0].from, Source::Device(d) if d.name.starts_with("Webcam")) && !v.changer);
    assert!(v.name == "Robot" && v.icon == "robot" && v.color == [1, 2, 3] && v.mic.out.level == 0.5 && !v.mic.stream.mute && v.mic.gate.on && v.mic.gain_db == 3.0 && v.mic.denoise.on);
    let w = c.params.voice(b).unwrap();
    assert!(w.feeds[0].level.mute && w.feeds[1].level.level == 0.25 && c.params.voices[0].id == b);
    assert!(c.cards.format == Format { bits: 32, rate: 96_000 } && c.cards.format_of(Key::Voice(a)) == Format { bits: 16, rate: 16_000 });
    let eq = &c.params.channel(0).unwrap().strip.eq;
    let wide = eq.wide.as_ref().unwrap();
    assert!(eq.advanced && wide[3].gain == 4.5 && wide[4].gain == *range::BAND.end() && wide[31].freq == 16.0 && eq.preset == "Custom");
    // None of these may do anything.
    for t in [
        r#"{"t":"feed","id":"$a","from":"$b","v":true}"#,
        r#"{"t":"feed","id":"$b","from":"$b","v":true}"#,
        r#"{"t":"feed","id":"$a","from":"d:made up","v":true}"#,
        r#"{"t":"feed","id":"c0","from":"sir","v":true}"#,
        r#"{"t":"addmic","from":"v999","changer":false}"#,
        r#"{"t":"quality","k":"c0","v":[16,16000]}"#,
        r#"{"t":"quality","k":"v999","v":[16,48000]}"#,
        r#"{"t":"quality","k":null,"v":[20,48000]}"#,
        r#"{"t":"quality","k":null,"v":null}"#,
        r#"{"t":"gains","id":"c0","v":[[32,1]]}"#,
        r#"{"t":"flat","id":"c1","v":[10]}"#,
        r#"{"t":"widen","id":"c1"}"#,
        r#"{"t":"preset","id":"$a","kind":"Game","mine":false,"v":"Flat"}"#,
        r#"{"t":"level","id":"v999","v":0.5}"#,
        r#"{"t":"remove","id":"v999"}"#,
    ] {
        assert!(say(t).is_err(), "{t}");
        assert!(state.get() == c, "{t}");
    }
    assert!(say(r#"{"t":"feed","id":"$a","from":"$b","v":true}"#).unwrap_err().contains("loop"));
    while state.peek(|c| c.params.voices.len()) < MAX_MICS {
        ok(r#"{"t":"addmic","from":"sir","changer":false}"#);
    }
    assert!(say(r#"{"t":"copy","id":"$a"}"#).unwrap_err().contains("most"));
    assert_eq!(say(r#"{"t":"flat","id":"c0","v":[3,4,31]}"#), Ok(()));
    assert_eq!(say(r#"{"t":"remove","id":"$a"}"#), Ok(()));
    assert_eq!(say(r#"{"t":"quality","k":"c0","v":[16,44100]}"#), Ok(()));
    assert_eq!(say(r#"{"t":"quality","k":"c0","v":null}"#), Ok(()));
    state.peek(|c| {
        assert!(c.params.voice(a).is_none() && c.cards.formats.is_empty());
        assert!(c.params.channel(0).unwrap().strip.eq.wide.as_ref().unwrap()[31] == wide_flat()[31]);
    });
}
