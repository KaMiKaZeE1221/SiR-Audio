//! Connections: a few fixed files, pairing, and one live line per open page.
use super::protocol::{self, Command, PACE};
use super::*;
use crate::config::{Action, State};
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::thread::{sleep, spawn};
use tungstenite::protocol::{Role, WebSocketConfig};
use tungstenite::{Error, Message, WebSocket};

/// Longest head of a request, body for pairing, and message on the live line.
const HEAD: usize = 8 * 1024;
const BODY: usize = 1024;
const MESSAGE: usize = 64 * 1024;
/// Anything but a page's layout is shorter than this. The longest is a whole voice.
const COMMAND: usize = 1024;
/// The largest sound file a page may send, and how long that may take.
pub const UPLOAD: usize = 25 * 1024 * 1024;
const UPLOAD_TIME: Duration = Duration::from_secs(180);
/// Open connections in all, and from one address.
const CONNECTIONS: usize = 48;
const PER_ADDRESS: usize = 16;
/// Messages a second from one page, and how many may come at once.
const RATE: f32 = 150.0;
const BURST: f32 = 300.0;
const COOKIE: &str = "sir_dashboard";

/// For demo mode and tests: this PC only.
pub fn loopback() -> Access {
    Access::Ready(vec![Place { ip: Ipv4Addr::LOCALHOST, prefix: 32 }])
}

struct Listener {
    at: SocketAddrV4,
    place: Place,
    stop: Arc<AtomicBool>,
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

/// Opens and closes the dashboard as the settings say. `find` looks at the
/// network and may be slow.
pub fn start(state: Arc<State>, find: fn() -> Access) {
    spawn(move || {
        let crowd = Arc::new(Crowd::default());
        let mut open: Vec<Listener> = Vec::new();
        let (mut access, mut looked) = (Access::NoNetwork, None::<Instant>);
        loop {
            let s = state.peek(|c| c.dashboard.clone());
            if s.on {
                if state.remote.recheck.swap(false, Relaxed) || looked.is_none_or(|t| t.elapsed() > Duration::from_secs(5)) {
                    access = find();
                    looked = Some(Instant::now());
                }
                let report = match &access {
                    Access::Ready(places) => {
                        open.retain(|l| l.at.port() == s.port && places.contains(&l.place));
                        let mut failed = None;
                        for place in places {
                            let at = SocketAddrV4::new(place.ip, s.port);
                            if open.iter().all(|l| l.at != at) {
                                match listen(at, *place, &state, &crowd) {
                                    Ok(l) => open.push(l),
                                    Err(e) => failed = Some(e),
                                }
                            }
                        }
                        match failed {
                            Some(e) if open.is_empty() => Report::Failed(match e.kind() {
                                ErrorKind::AddrInUse | ErrorKind::PermissionDenied => format!("Port {} is used by another program. Choose another one.", s.port),
                                _ => format!("Windows wouldn't open port {}: {e}", s.port),
                            }),
                            _ => Report::Open(open.iter().map(|l| l.at).collect()),
                        }
                    }
                    why => {
                        open.clear();
                        Report::Waiting(why.clone())
                    }
                };
                state.remote.set_report(report);
            } else {
                open.clear();
                looked = None;
                state.remote.take_back_offer();
                state.remote.set_report(Report::Off);
            }
            sleep(Duration::from_millis(250));
        }
    });
}

fn listen(at: SocketAddrV4, place: Place, state: &Arc<State>, crowd: &Arc<Crowd>) -> std::io::Result<Listener> {
    let socket = TcpListener::bind(at)?;
    socket.set_nonblocking(true)?;
    let stop = Arc::new(AtomicBool::new(false));
    let (flag, state, crowd) = (stop.clone(), state.clone(), crowd.clone());
    spawn(move || {
        while !flag.load(Relaxed) {
            match socket.accept() {
                Ok((stream, SocketAddr::V4(from))) if place.neighbour(*from.ip()) => {
                    // Too many: closed without a word.
                    let Some(seat) = crowd.enter((*from.ip()).into()) else { continue };
                    let (state, stop) = (state.clone(), flag.clone());
                    spawn(move || {
                        let _seat = seat;
                        let _ = Visit { state: &state, stop: &stop, at }.serve(stream);
                    });
                }
                Ok(_) => {}
                Err(_) => sleep(Duration::from_millis(40)),
            }
        }
    });
    Ok(Listener { at, place, stop })
}

#[derive(Default)]
struct Crowd(Mutex<HashMap<IpAddr, usize>>);

struct Seat(Arc<Crowd>, IpAddr);

impl Crowd {
    fn enter(self: &Arc<Self>, who: IpAddr) -> Option<Seat> {
        let mut g = self.0.lock().unwrap();
        if g.values().sum::<usize>() >= CONNECTIONS || g.get(&who).is_some_and(|n| *n >= PER_ADDRESS) {
            return None;
        }
        *g.entry(who).or_default() += 1;
        Some(Seat(self.clone(), who))
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        let mut g = self.0 .0.lock().unwrap();
        if let Some(n) = g.get_mut(&self.1) {
            *n -= 1;
            if *n == 0 {
                g.remove(&self.1);
            }
        }
    }
}

#[derive(Default)]
struct Request {
    method: String,
    path: String,
    host: String,
    origin: Option<String>,
    token: Option<String>,
    socket_key: Option<String>,
    length: usize,
    /// Of a sound file: its name, and the board it is for.
    name: Option<String>,
    board: u32,
}

/// Holding goes on for this long after the page was last heard of it.
const HELD: Duration = Duration::from_millis(1500);

/// What one page holds down. Lets go by itself when the page goes silent or away.
struct Grip<'a> {
    state: &'a State,
    line: u64,
    held: Vec<(Action, Instant)>,
}

impl<'a> Grip<'a> {
    fn new(state: &'a State) -> Self {
        Self { state, line: state.remote.lines.fetch_add(1, Relaxed), held: Vec::new() }
    }

    fn press(&mut self, a: Action) -> Result<(), &'static str> {
        self.held.retain(|h| h.0 != a);
        self.held.push((a, Instant::now() + HELD));
        self.state.remote.holds.lock().unwrap().press((self.line, a), a, self.state)
    }

    fn keep(&mut self, a: Action) {
        if let Some(h) = self.held.iter_mut().find(|h| h.0 == a) {
            h.1 = Instant::now() + HELD;
        }
    }

    /// Lets go of all but those.
    fn retain(&mut self, still: impl Fn(&(Action, Instant)) -> bool) {
        let before = self.held.len();
        self.held.retain(still);
        if self.held.len() != before {
            self.state.remote.holds.lock().unwrap().check(self.state, |by| by.0 != self.line || self.held.iter().any(|h| h.0 == by.1));
        }
    }
}

impl Drop for Grip<'_> {
    fn drop(&mut self) {
        self.retain(|_| false);
    }
}

/// A file that is only needed for a moment.
struct Passing(std::path::PathBuf);

impl Drop for Passing {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// "My%20sound.mp3" as it was, without anything odd in it.
fn unescape(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        if b[i] == b'%' {
            out.push(u8::from_str_radix(std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    let s: String = String::from_utf8(out).ok()?.chars().filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | ':')).collect();
    let skip = s.chars().count().saturating_sub(120);
    Some(s.chars().skip(skip).collect())
}

struct Visit<'a> {
    state: &'a State,
    stop: &'a AtomicBool,
    at: SocketAddrV4,
}

type Io<T> = std::io::Result<T>;

fn bad() -> std::io::Error {
    ErrorKind::InvalidData.into()
}

/// Reads until `done` says how much is enough, within five seconds in all.
fn read_until(s: &mut TcpStream, buf: &mut Vec<u8>, most: usize, until: Instant, done: impl Fn(&[u8]) -> bool) -> Io<()> {
    let mut part = [0; 2048];
    while !done(buf) {
        if buf.len() >= most {
            return Err(bad());
        }
        let left = until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()).ok_or(ErrorKind::TimedOut)?;
        s.set_read_timeout(Some(left))?;
        match s.read(&mut part)? {
            0 => return Err(ErrorKind::UnexpectedEof.into()),
            n => buf.extend(&part[..n]),
        }
    }
    Ok(())
}

fn parse(head: &[u8]) -> Option<Request> {
    let mut list = [httparse::EMPTY_HEADER; 64];
    let mut r = httparse::Request::new(&mut list);
    r.parse(head).ok()?.is_complete().then_some(())?;
    let mut q = Request { method: r.method?.into(), path: r.path?.split('?').next()?.into(), ..Default::default() };
    let mut hosts = 0;
    for h in r.headers.iter() {
        let v = std::str::from_utf8(h.value).ok()?.trim();
        match h.name.to_ascii_lowercase().as_str() {
            "host" => {
                q.host = v.to_ascii_lowercase();
                hosts += 1;
            }
            "origin" => q.origin = Some(v.to_ascii_lowercase()),
            "cookie" => q.token = v.split(';').filter_map(|c| c.trim().split_once('=')).find(|c| c.0 == COOKIE).map(|c| c.1.into()).or(q.token),
            "sec-websocket-key" => q.socket_key = Some(v.into()),
            "content-length" => q.length = v.parse().ok()?,
            "x-name" => q.name = Some(unescape(v)?),
            "x-board" => q.board = v.parse().ok()?,
            // Nobody honest needs this here.
            "transfer-encoding" => return None,
            _ => {}
        }
    }
    (hosts == 1).then_some(q)
}

/// The page itself. Nothing is read from disk.
fn file(path: &str) -> Option<(&'static str, &'static [u8])> {
    use egui_phosphor::Variant;
    const TTF: &str = "font/ttf";
    Some(match path {
        "/" => ("text/html; charset=utf-8", include_bytes!("page/index.html")),
        "/app.js" => ("text/javascript; charset=utf-8", include_bytes!("page/app.js")),
        "/play.js" => ("text/javascript; charset=utf-8", include_bytes!("page/play.js")),
        "/layouts.js" => ("text/javascript; charset=utf-8", include_bytes!("page/layouts.js")),
        "/panel.js" => ("text/javascript; charset=utf-8", include_bytes!("page/panel.js")),
        "/app.css" => ("text/css; charset=utf-8", include_bytes!("page/app.css")),
        "/manifest.json" => ("application/manifest+json", include_bytes!("page/manifest.json")),
        "/icon.png" => ("image/png", include_bytes!("../../assets/icon/icon-256.png")),
        "/text.ttf" => (TTF, include_bytes!("../../assets/Barlow-Medium.ttf")),
        "/strong.ttf" => (TTF, include_bytes!("../../assets/Barlow-SemiBold.ttf")),
        "/icons.ttf" => (TTF, Variant::Regular.font_bytes()),
        "/icons-filled.ttf" => (TTF, Variant::Fill.font_bytes()),
        "/icons-bold.ttf" => (TTF, Variant::Bold.font_bytes()),
        "/icons-fine.ttf" => (TTF, Variant::Light.font_bytes()),
        _ => return None,
    })
}

impl Visit<'_> {
    fn serve(&self, mut s: TcpStream) -> Io<()> {
        s.set_nonblocking(false)?;
        s.set_nodelay(true)?;
        s.set_write_timeout(Some(Duration::from_secs(10)))?;
        let until = Instant::now() + Duration::from_secs(5);
        let mut buf = Vec::new();
        let end = |b: &[u8]| b.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4);
        read_until(&mut s, &mut buf, HEAD, until, |b| end(b).is_some())?;
        let body = buf.split_off(end(&buf).ok_or_else(bad)?);
        let Some(q) = parse(&buf) else { return self.answer(&mut s, 400, "text/plain", b"", "", "") };
        // Another site may point its own name at this address; then the name
        // gives it away.
        if !self.is_me(&q.host) {
            detail!("Dashboard: refused a request for another host name");
            return self.answer(&mut s, 403, "text/plain", b"Wrong address", "", "");
        }
        let own_page = q.origin.as_deref() == Some(&format!("http://{}", q.host));
        let device = q.token.as_ref().and_then(|t| self.state.remote.device_with(t));
        match (q.method.as_str(), q.path.as_str()) {
            ("GET", "/live") => {
                let (Some(key), true) = (&q.socket_key, own_page) else {
                    return self.answer(&mut s, 403, "text/plain", b"", "", &q.host);
                };
                let Some(d) = device else { return self.answer(&mut s, 401, "text/plain", b"", "", &q.host) };
                let accept = tungstenite::handshake::derive_accept_key(key.as_bytes());
                write!(s, "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n")?;
                self.live(s, body, d)
            }
            ("GET", "/me") => {
                let text = format!("{{\"paired\":{}}}", device.is_some());
                self.answer(&mut s, 200, "application/json", text.as_bytes(), "Cache-Control: no-store\r\n", &q.host)
            }
            ("POST", "/pair") if !own_page => self.answer(&mut s, 403, "text/plain", b"", "", &q.host),
            ("POST", "/pair") => {
                #[derive(Deserialize)]
                struct Ask {
                    code: String,
                    #[serde(default)]
                    name: String,
                }
                if q.length > BODY || body.len() > BODY {
                    return self.answer(&mut s, 413, "text/plain", b"", "", &q.host);
                }
                let mut body = body;
                read_until(&mut s, &mut body, BODY + 1, until, |b| b.len() >= q.length)?;
                let Ok(ask) = serde_json::from_slice::<Ask>(&body[..q.length]) else {
                    return self.answer(&mut s, 400, "text/plain", b"", "", &q.host);
                };
                match self.state.remote.pair(&ask.code, &ask.name) {
                    Ok(token) => {
                        let cookie = format!("Set-Cookie: {COOKIE}={token}; Path=/; Max-Age=34560000; HttpOnly; SameSite=Strict\r\nCache-Control: no-store\r\n");
                        self.answer(&mut s, 200, "application/json", b"{\"ok\":true}", &cookie, &q.host)
                    }
                    Err(e) => {
                        let why = match e {
                            Refused::Wrong => "wrong",
                            Refused::Closed => "closed",
                            Refused::Full => "full",
                        };
                        // Slows down guessing even more.
                        sleep(Duration::from_millis(400));
                        self.answer(&mut s, 403, "application/json", format!("{{\"why\":\"{why}\"}}").as_bytes(), "Cache-Control: no-store\r\n", &q.host)
                    }
                }
            }
            ("POST", "/sound") => {
                let (code, text) = match device {
                    _ if !own_page => (403, String::new()),
                    None => (401, String::new()),
                    Some(d) if d.view_only => (403, String::new()),
                    Some(_) if q.length == 0 => (400, String::new()),
                    Some(_) if q.length > UPLOAD || body.len() > q.length => (413, String::new()),
                    Some(d) => match self.receive(&mut s, &body, &q) {
                        Ok(id) => {
                            note!("Dashboard: {} added a sound", d.name);
                            (200, format!("{{\"id\":{id}}}"))
                        }
                        Err(why) => (400, serde_json::json!({ "why": why }).to_string()),
                    },
                };
                self.answer(&mut s, code, "application/json", text.as_bytes(), "Cache-Control: no-store\r\n", &q.host)
            }
            ("GET", path) => match file(path) {
                Some((kind, data)) => {
                    let keep = if path.ends_with(".ttf") { "Cache-Control: max-age=604800\r\n" } else { "Cache-Control: no-cache\r\n" };
                    self.answer(&mut s, 200, kind, data, keep, &q.host)
                }
                None => self.answer(&mut s, 404, "text/plain", b"", "", &q.host),
            },
            _ => self.answer(&mut s, 405, "text/plain", b"", "", &q.host),
        }
    }

    /// Takes a sound file, first into a file of its own. What it is called and
    /// what it says it is doesn't matter: it is only kept if it can be played.
    fn receive(&self, s: &mut TcpStream, start: &[u8], q: &Request) -> Result<u32, &'static str> {
        const LOST: &str = "The file didn't arrive.";
        const DISK: &str = "The PC couldn't save it.";
        let _one = self.state.remote.receiving.lock().unwrap_or_else(|e| e.into_inner());
        let temp = Passing(std::env::temp_dir().join(format!("sir-audio-{}.part", hex(&random::<8>()))));
        let mut to = std::fs::File::create_new(&temp.0).map_err(|_| DISK)?;
        to.write_all(start).map_err(|_| DISK)?;
        let (mut left, until) = (q.length - start.len(), Instant::now() + UPLOAD_TIME);
        let mut part = vec![0; 64 * 1024];
        s.set_read_timeout(Some(Duration::from_secs(10))).map_err(|_| LOST)?;
        while left > 0 {
            if Instant::now() > until || self.stop.load(Relaxed) {
                return Err(LOST);
            }
            let most = left.min(part.len());
            let n = s.read(&mut part[..most]).ok().filter(|n| *n > 0).ok_or(LOST)?;
            to.write_all(&part[..n]).map_err(|_| DISK)?;
            left -= n;
        }
        drop(to);
        self.state.import_one(&temp.0, q.name.as_deref().unwrap_or("Sound"), q.board)
    }

    fn is_me(&self, host: &str) -> bool {
        let port = self.at.port();
        let names = [self.at.ip().to_string()].into_iter();
        let local = self.at.ip().is_loopback().then(|| "localhost".to_string());
        let pc = std::env::var("COMPUTERNAME").ok().map(|n| n.to_lowercase());
        names.chain(local).chain(pc.iter().flat_map(|n| [n.clone(), format!("{n}.local")])).any(|n| host == format!("{n}:{port}") || (port == 80 && host == n))
    }

    fn answer(&self, s: &mut TcpStream, code: u16, kind: &str, body: &[u8], extra: &str, host: &str) -> Io<()> {
        let word = match code {
            200 => "OK",
            400 => "Bad Request",
            401 => "Unauthorized",
            403 => "Forbidden",
            404 => "Not Found",
            413 => "Too Large",
            _ => "Not Allowed",
        };
        // Older Safari doesn't count the live line as 'self'. `host` was checked.
        let live = if host.is_empty() { String::new() } else { format!(" ws://{host}") };
        write!(
            s,
            "HTTP/1.1 {code} {word}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\
             Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; font-src 'self'; img-src 'self'; manifest-src 'self'; connect-src 'self'{live}; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\n\
             X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nX-Frame-Options: DENY\r\n\r\n",
            body.len()
        )?;
        s.write_all(body)?;
        s.flush()
    }

    /// Talks to one open page until either side has had enough.
    fn live(&self, s: TcpStream, early: Vec<u8>, device: Device) -> Io<()> {
        s.set_nonblocking(true)?;
        let config = WebSocketConfig::default().max_message_size(Some(MESSAGE)).max_frame_size(Some(MESSAGE)).write_buffer_size(0).max_write_buffer_size(1024 * 1024);
        let mut ws = WebSocket::from_partially_read(s, early, Role::Server, Some(config));
        let remote = &self.state.remote;
        let _online = remote.arrive(&device.id);
        note!("Dashboard: {} connected", device.name);
        let waits = |e: &Error| matches!(e, Error::Io(e) if e.kind() == ErrorKind::WouldBlock);
        let (mut told, mut next, mut heard, mut pinged) = (Arc::<str>::from(""), Instant::now(), Instant::now(), Instant::now());
        let (mut allowance, mut filled) = (BURST, Instant::now());
        // Since when the other side hasn't taken what was sent.
        let mut stuck: Option<Instant> = None;
        let mut me = (device.name.clone(), device.view_only);
        let mut grip = Grip::new(self.state);
        let mut parts: HashMap<String, Arc<str>> = HashMap::new();
        let mut refused: Option<&str> = None;
        let changed = remote.changed(&device.id);
        let mut first = Some(protocol::hello(&device).to_string());
        let why = 'talk: loop {
            if self.stop.load(Relaxed) {
                break "the dashboard was closed";
            }
            loop {
                match ws.read() {
                    Ok(m) => {
                        heard = Instant::now();
                        allowance = (allowance + filled.elapsed().as_secs_f32() * RATE).min(BURST) - 1.0;
                        filled = Instant::now();
                        if allowance < 0.0 {
                            break 'talk "it sent too much";
                        }
                        match m {
                            Message::Text(t) => match self.obey(&t, &device.id, &mut grip) {
                                Err(()) => break 'talk "it sent something unknown",
                                Ok("") => {}
                                Ok(why) => refused = Some(why),
                            },
                            Message::Binary(_) => break 'talk "it sent something unknown",
                            Message::Close(_) => break 'talk "it left",
                            _ => {}
                        }
                    }
                    Err(e) if waits(&e) => break,
                    Err(Error::Capacity(_)) => break 'talk "it sent too much",
                    Err(_) => break 'talk "it left",
                }
            }
            if Instant::now() >= next {
                next = Instant::now() + PACE;
                let Some(d) = remote.device(&device.id) else { break "it was removed" };
                if remote.changed(&device.id) != changed {
                    break "its pages were imported";
                }
                if heard.elapsed() > Duration::from_secs(40) {
                    break "it went silent";
                }
                let mut send = Vec::new();
                send.extend(first.take());
                let now = Instant::now();
                grip.retain(|h| h.1 > now && !d.view_only);
                if me != (d.name.clone(), d.view_only) {
                    me = (d.name, d.view_only);
                    send.push(serde_json::json!({ "t": "you", "name": me.0, "view": me.1 }).to_string());
                }
                // A slow line gets the latest news later, not all of it.
                let clear = match ws.flush() {
                    Ok(()) => true,
                    Err(e) if waits(&e) => false,
                    Err(_) => break "it left",
                };
                match (clear, stuck) {
                    (true, _) => stuck = None,
                    (false, None) => stuck = Some(Instant::now()),
                    (false, Some(t)) if t.elapsed() > Duration::from_secs(8) => break "it stopped listening",
                    _ => {}
                }
                if clear {
                    let news = remote.cache.lock().unwrap().look(self.state);
                    if news.state != told {
                        send.push(news.state.to_string());
                        told = news.state;
                    }
                    parts.retain(|id, _| news.parts.iter().any(|p| p.0 == *id));
                    for (id, text) in news.parts {
                        if parts.get(&id) != Some(&text) {
                            send.push(text.to_string());
                            parts.insert(id, text);
                        }
                    }
                    send.extend(refused.take().map(|why| serde_json::json!({ "t": "no", "why": why }).to_string()));
                    send.push(news.meters.to_string());
                }
                for text in send {
                    match ws.send(Message::text(text)) {
                        Ok(()) => {}
                        Err(e) if waits(&e) => {}
                        Err(_) => break 'talk "it left",
                    }
                }
                if pinged.elapsed() > Duration::from_secs(15) {
                    pinged = Instant::now();
                    let _ = ws.send(Message::Ping(Default::default()));
                }
            }
            sleep(Duration::from_millis(6));
        };
        let _ = ws.close(None);
        let _ = ws.flush();
        note!("Dashboard: {} disconnected, because {why}", me.0);
        Ok(())
    }

    /// An error for anything the page would never send, or else why it couldn't
    /// be done, if there is something to say.
    fn obey(&self, text: &str, id: &str, grip: &mut Grip) -> Result<&'static str, ()> {
        let cmd = serde_json::from_str::<Command>(text).map_err(drop)?;
        let remote = &self.state.remote;
        if let Command::Layout { v } = cmd {
            if v.is_object() || v.is_null() {
                remote.with(id, |d| d.layout = v);
                return Ok("");
            }
            return Err(());
        }
        if text.len() > COMMAND && !matches!(cmd, Command::Savelayout { page: Some(_), .. }) {
            return Err(());
        }
        if remote.device(id).is_some_and(|d| !d.view_only) {
            return Ok(match cmd {
                Command::Press { k, id } => grip.press(k.action(id)),
                Command::Keep { k, id } => {
                    grip.keep(k.action(id));
                    Ok(())
                }
                Command::Let { k, id } => {
                    let a = k.action(id);
                    grip.retain(|h| h.0 != a);
                    Ok(())
                }
                cmd => protocol::apply(cmd, self.state),
            }.err().unwrap_or(""));
        }
        Ok("")
    }
}
