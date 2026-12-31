mod channel;
mod dashboard;
mod disguises;
mod eq_view;
pub mod icons;
mod keys;
pub use keys::keys_name;
mod looks;
mod mixer;
mod moving;
mod settings;
mod sounds;
pub mod theme;
pub mod voices;
mod widgets;

use crate::cards::{CardState, Format, Key as CardKey};
use crate::config::*;
use crate::disguises::{Disguise, DisguiseId};
use crate::engine::{MASTER_METER, METERS, MIC_METER, STREAM_METER, VOICE_METER};
use crate::params::*;
use crate::sounds::{Sound, SoundId};
use eframe::egui::*;
use std::collections::HashMap;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use theme::*;
use widgets::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Mixer,
    /// A channel, an added mic, or `MIC`.
    Channel(ChannelId),
    /// What an added mic should be made from.
    NewMic,
    Soundboard,
    /// One sound, with its wave.
    Sound(SoundId),
    Voices,
    /// One voice, with everything it is made of.
    Disguise(DisguiseId),
    Settings(Tab),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    General,
    Devices,
    Appearance,
    Shortcuts,
    Dashboard,
}

enum Gone {
    Channel(Channel),
    /// And the mics that were mixed from it.
    Voice(Voice, Vec<(ChannelId, Feed)>),
    /// And the board it was on.
    Sound(Sound, u32),
    Board(crate::sounds::Board),
    Disguise(Disguise),
}

/// Everything needed to bring a removed channel or mic back.
struct Removed {
    what: Gone,
    at: usize,
    formats: Vec<(CardKey, Format)>,
    apps: Vec<String>,
    keys: Vec<(Action, Hotkey)>,
    catch_all: bool,
}

impl Removed {
    fn of(what: Gone) -> Self {
        Self { what, at: 0, formats: Vec::new(), apps: Vec::new(), keys: Vec::new(), catch_all: false }
    }
}

struct Notice {
    text: String,
    glyph: &'static str,
    until: f64,
    undo: Option<Removed>,
}

pub struct App {
    state: Arc<State>,
    pub page: Page,
    eq: eq_view::EqView,
    meters: Vec<Meter>,
    drawn: Instant,
    /// The last time there was any sound.
    heard: Instant,
    icons: HashMap<String, TextureHandle>,
    mark: TextureHandle,
    preset_name: String,
    preset_import: String,
    notice: Option<Notice>,
    /// The shortcut waiting for keys.
    capturing: Option<Action>,
    /// Keys chosen for the first action that already belong to the second.
    conflict: Option<(Action, Hotkey, Action)>,
    /// The sound device that somebody wants to turn off, or all of them. Apps
    /// lose it, so that is asked first.
    turning_off: Option<Off>,
    /// Exporting and importing all settings.
    moving: moving::Moving,
    /// Put the cursor in the name field on the next frame.
    naming: bool,
    /// The paired device whose name is being typed.
    renaming: Option<(String, String)>,
    desk: sounds::Desk,
    dressing: disguises::Dressing,
    /// The sounds that come with the app were asked for.
    starters: bool,
}

/// The page that was open when the window was closed to the tray.
static LAST: Mutex<Page> = Mutex::new(Page::Mixer);
/// No channel has this id.
const NO_TAP: ChannelId = MIC - 1;

pub fn target_of(p: &Params, id: ChannelId) -> Target {
    match id {
        MIC => Target::Mic,
        _ if p.voice(id).is_some() => Target::Voice(id),
        _ => Target::Channel(id),
    }
}

fn eq_of(p: &mut Params, id: ChannelId) -> &mut Eq {
    if let Some(i) = p.channels.iter().position(|c| c.id == id) {
        return &mut p.channels[i].strip.eq;
    }
    match p.voices.iter().position(|v| v.id == id) {
        Some(i) => &mut p.voices[i].mic.eq,
        None => &mut p.mic.eq,
    }
}

impl App {
    pub fn new(ctx: &Context, state: Arc<State>) -> Self {
        theme::fonts(ctx);
        theme::wear(ctx, &state.peek(|c| c.looks));
        let art = app_mark();
        let size = [art.width as usize, art.height as usize];
        let mark = ctx.load_texture("mark", ColorImage::from_rgba_unmultiplied(size, &art.rgba), SMOOTH);
        Self {
            state,
            page: *LAST.lock().unwrap(),
            eq: Default::default(),
            meters: vec![Meter::default(); METERS],
            drawn: Instant::now(),
            heard: Instant::now(),
            icons: HashMap::new(),
            mark,
            preset_name: String::new(),
            preset_import: String::new(),
            notice: None,
            capturing: None,
            conflict: None,
            turning_off: None,
            moving: Default::default(),
            naming: false,
            renaming: None,
            desk: Default::default(),
            dressing: Default::default(),
            starters: false,
        }
    }

    fn make_default(&mut self, ui: &Ui, id: &str) {
        #[cfg(windows)]
        let ok = crate::win::system::set_default_output(id);
        #[cfg(not(windows))]
        let ok = !id.is_empty();
        let (glyph, text) = if ok { (icons::CHECK, "Done. That's the Windows default now.") } else { (icons::WARN, "Windows refused that change.") };
        self.say(ui, glyph, text);
    }

    fn say(&mut self, ui: &Ui, glyph: &'static str, text: impl Into<String>) {
        self.notice = Some(Notice { text: text.into(), glyph, until: ui.input(|i| i.time) + 4.0, undo: None });
    }

    fn add_channel(&mut self, ui: &Ui, c: &mut Config) -> Option<ChannelId> {
        let id = c.params.add_channel();
        if id.is_none() {
            self.say(ui, icons::INFO, format!("{MAX_CHANNELS} channels is the most there can be."));
        }
        id
    }

    /// Adds a channel and opens it, ready to be named.
    fn new_channel(&mut self, ui: &Ui, c: &mut Config) {
        if let Some(id) = self.add_channel(ui, c) {
            self.page = Page::Channel(id);
            self.naming = true;
        }
    }

    fn remove_channel(&mut self, ui: &Ui, c: &mut Config, id: ChannelId) {
        let Some(at) = c.params.channels.iter().position(|ch| ch.id == id) else { return };
        let removed = Removed {
            what: Gone::Channel(c.params.channels[at].clone()),
            at,
            formats: c.cards.formats.iter().filter(|f| f.0 == CardKey::Channel(id)).copied().collect(),
            apps: c.rules.iter().filter(|r| *r.1 == Some(id)).map(|r| r.0.clone()).collect(),
            keys: c.hotkeys.iter().filter(|h| h.0.target() == Some(Target::Channel(id))).copied().collect(),
            catch_all: c.catch_all == Some(id),
        };
        let name = c.params.channels[at].name.clone();
        c.remove_channel(id);
        self.removed(ui, id, name, removed);
    }

    fn remove_voice(&mut self, ui: &Ui, c: &mut Config, id: ChannelId) {
        let Some(at) = c.params.voices.iter().position(|v| v.id == id) else { return };
        let (voice, name) = (c.params.voices[at].clone(), c.params.voices[at].name.clone());
        let from = |f: &&Feed| f.from == Source::Mic(id);
        let feeds = c.params.voices.iter().flat_map(|v| v.feeds.iter().filter(from).map(|f| (v.id, f.clone()))).collect();
        let removed = Removed {
            what: Gone::Voice(voice, feeds),
            at,
            formats: c.cards.formats.iter().filter(|f| matches!(f.0, CardKey::Voice(v) | CardKey::Return(v) if v == id)).copied().collect(),
            apps: Vec::new(),
            keys: c.hotkeys.iter().filter(|h| h.0.target() == Some(Target::Voice(id))).copied().collect(),
            catch_all: false,
        };
        c.remove_voice(id);
        self.removed(ui, id, name, removed);
    }

    fn removed(&mut self, ui: &Ui, id: ChannelId, name: String, removed: Removed) {
        if self.page == Page::Channel(id) {
            self.page = Page::Mixer;
        }
        self.gone(ui, name, removed);
    }

    /// Says so, with a way back.
    fn gone(&mut self, ui: &Ui, name: String, removed: Removed) {
        self.notice = Some(Notice {
            text: format!("{name} removed"),
            glyph: icons::REMOVE,
            until: ui.input(|i| i.time) + 10.0,
            undo: Some(removed),
        });
    }

    fn put_back(c: &mut Config, r: Removed) {
        let id = match r.what {
            Gone::Channel(ch) => {
                let id = ch.id;
                c.params.channels.insert(r.at.min(c.params.channels.len()), ch);
                id
            }
            Gone::Voice(v, feeds) => {
                let id = v.id;
                c.params.voices.insert(r.at.min(c.params.voices.len()), v);
                for (to, feed) in feeds {
                    if c.params.feed_problem(to, &feed.from).is_none() {
                        c.params.voice_mut(to).into_iter().for_each(|v| v.feeds.push(feed.clone()));
                    }
                }
                id
            }
            Gone::Sound(s, board) => {
                let id = s.id;
                c.sounds.gone.retain(|f| *f != s.file);
                let at = c.sounds.boards.iter().position(|b| b.id == board).unwrap_or(0);
                if let Some(b) = c.sounds.boards.get_mut(at) {
                    b.sounds.insert(r.at.min(b.sounds.len()), s);
                }
                id
            }
            Gone::Board(b) => {
                let id = b.id;
                c.sounds.gone.retain(|f| b.sounds.iter().all(|s| s.file != *f));
                match c.sounds.board_mut(id) {
                    // The last one stays, only empty.
                    Some(same) => *same = b,
                    None => {
                        let at = r.at.min(c.sounds.boards.len());
                        c.sounds.boards.insert(at, b);
                    }
                }
                id
            }
            Gone::Disguise(d) => {
                let id = d.id;
                let at = r.at.min(c.params.disguises.len());
                c.params.disguises.insert(at, d);
                id
            }
        };
        for (key, format) in r.formats {
            c.cards.set_format(key, Some(format));
        }
        c.rules.extend(r.apps.into_iter().map(|a| (a, Some(id))));
        for (action, keys) in r.keys {
            if c.used_by(keys).is_none() {
                c.bind(action, Some(keys));
            }
        }
        if r.catch_all {
            c.catch_all = Some(id);
        }
    }

    // ---- the rail on the left ----

    fn rail_item(&mut self, ui: &mut Ui, page: Page, glyph: &str, name: &str, color: Color32, muted: bool) -> Response {
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
        let on = match (self.page, page) {
            (Page::Settings(_), Page::Settings(_)) | (Page::Sound(_), Page::Soundboard) | (Page::Disguise(_), Page::Voices) => true,
            (a, b) => a == b,
        };
        r.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
        let p = ui.painter();
        let t = ui.ctx().animate_bool_responsive(r.id.with("on"), on);
        p.rect_filled(rect, rd(8.0), surface(ui, &r, pal().rail).lerp_to_gamma(pal().raised, t));
        if t > 0.0 {
            let bar = Rect::from_center_size(pos2(rect.left() + 2.0, rect.center().y), vec2(3.0, 18.0 * t));
            p.rect_filled(bar, 1.5, color);
        }
        let ink = if on || r.hovered() { pal().text } else { pal().dim };
        let at = pos2(rect.left() + 22.0, rect.center().y);
        if on {
            mark(p, at, glyph, 20.0, color);
        } else {
            icon(p, at, glyph, 20.0, color.lerp_to_gamma(pal().dim, 0.35));
        }
        let room = Rect::from_min_max(pos2(rect.left() + 42.0, rect.top()), pos2(rect.right() - if muted { 32.0 } else { 10.0 }, rect.bottom()));
        let cut = line(p, room, Align::Min, name, if on { strong(15.0) } else { plain(15.0) }, ink);
        if muted {
            let glyph = if page == Page::Channel(MIC) { icons::MIC_MUTED } else { icons::MUTED };
            icon(p, pos2(rect.right() - 18.0, rect.center().y), glyph, 15.0, pal().mute.lerp_to_gamma(pal().text, 0.2));
        }
        ring(ui, &r, 8.0);
        if r.clicked() {
            self.page = page;
        }
        if cut { r.on_hover_text(name) } else { r }
    }

    fn rail(&mut self, ui: &mut Ui, c: &mut Config, status: &Status) {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            ui.add(Image::new((self.mark.id(), Vec2::splat(32.0))));
            ui.label(RichText::new("SiR Audio").font(strong(19.0)));
        });
        ui.add_space(16.0);
        self.rail_item(ui, Page::Mixer, icons::MIXER, "Mixer", pal().accent, false);
        let r = self.rail_item(ui, Page::Soundboard, icons::BOARD, "Soundboard", pal().accent, false);
        if self.state.shared.deck.busy() {
            ui.painter().circle_filled(pos2(r.rect.right() - 18.0, r.rect.center().y), 4.0, pal().live);
        }
        // Whoever talks with another voice should never have to wonder.
        let worn = std::iter::once(&c.params.mic).chain(c.params.voices.iter().map(|v| &v.mic)).find_map(|m| c.params.wearing(m)).map(|d| (d.name.clone(), rgb(d.color)));
        match worn {
            Some((name, color)) => {
                let r = self.rail_item(ui, Page::Voices, icons::CHANGER, &name, color, false);
                let p = ui.painter();
                p.rect_stroke(r.rect, rd(8.0), Stroke::new(1.5, color), StrokeKind::Inside);
                p.circle_filled(pos2(r.rect.right() - 18.0, r.rect.center().y), 4.0, pal().live);
                r.on_hover_text("The voice changer is on");
            }
            None => drop(self.rail_item(ui, Page::Voices, icons::CHANGER, "Voice changer", pal().accent, false)),
        }
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(RichText::new("Channels").font(strong(12.5)).color(pal().faint));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, icons::ADD, "Add a channel", 28.0).clicked() {
                    self.new_channel(ui, c);
                }
            });
        });
        // What has to fit underneath: mics, settings and the start button.
        let free = ui.available_height() - 283.0;
        let mics = (c.params.voices.len() as f32 * 40.0).min((free - c.params.channels.len() as f32 * 40.0).max(120.0));
        let room = (free - mics).max(80.0);
        ScrollArea::vertical().id_salt("channels").max_height(room).show(ui, |ui| {
            ui.set_width(ui.available_width());
            for i in 0..c.params.channels.len() {
                let ch = &c.params.channels[i];
                let (id, name, muted) = (ch.id, ch.name.clone(), ch.strip.monitor.mute);
                let (glyph, color) = look(Target::Channel(id), &c.params);
                ui.push_id(id, |ui| self.rail_item(ui, Page::Channel(id), glyph, &name, color, muted));
            }
        });
        ui.add_space(8.0);
        hairline(ui);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            ui.label(RichText::new("Mics").font(strong(12.5)).color(pal().faint));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icon_button(ui, icons::ADD, "Add a mic", 28.0).clicked() {
                    self.page = Page::NewMic;
                }
            });
        });
        {
            let (glyph, color) = look(Target::Mic, &c.params);
            self.rail_item(ui, Page::Channel(MIC), glyph, "Mic", color, c.params.mic.out.mute)
        };
        ScrollArea::vertical().id_salt("mics").max_height(mics).show(ui, |ui| {
            ui.set_width(ui.available_width());
            for i in 0..c.params.voices.len() {
                let v = &c.params.voices[i];
                let (id, name, muted) = (v.id, v.name.clone(), v.mic.out.mute);
                let (glyph, color) = look(Target::Voice(id), &c.params);
                ui.push_id(id, |ui| self.rail_item(ui, Page::Channel(id), glyph, &name, color, muted));
            }
        });
        ui.add_space(8.0);
        hairline(ui);
        ui.add_space(4.0);
        let news = self.state.updates.waiting();
        ui.horizontal(|ui| {
            ui.set_min_height(28.0);
            ui.add_space(6.0);
            ui.label(RichText::new("Settings").font(strong(12.5)).color(pal().faint));
        });
        let r = self.rail_item(ui, Page::Settings(Tab::General), icons::SETTINGS, "All settings", pal().accent, false);
        if news {
            ui.painter().circle_filled(pos2(r.rect.right() - 18.0, r.rect.center().y), 4.0, pal().live);
            r.on_hover_text("A new version is available");
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(16.0);
            let problem = c.device_problem(c.own_devices(&status.driver));
            let (label, look) = if c.running { ("Stop mixer", Look::Plain) } else { ("Start mixer", Look::Main) };
            let r = ui.add_enabled_ui(c.running || problem.is_none(), |ui| wide_button(ui, icons::POWER, label, look, 40.0)).inner;
            if let Some(p) = problem.filter(|_| !c.running) {
                r.on_disabled_hover_text(p);
            } else if r.clicked() {
                c.running = !c.running;
            }
            ui.add_space(8.0);
            let (color, text) = match (c.running, status.live, status.progress) {
                (false, ..) => (pal().faint, "Mixer is off".into()),
                (true, _, Some((n, all))) => (pal().warn, format!("Starting: {n} of {all} devices")),
                (true, true, _) => (pal().live, "Mixer is on".into()),
                (true, false, _) => (pal().warn, "Starting".to_string()),
            };
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 7.0, color.gamma_multiply(0.22));
                ui.painter().circle_filled(r.center(), 3.5, color);
                ui.label(RichText::new(text).size(13.0).color(pal().dim));
            });
        });
    }

    // ---- shared bits ----

    /// The real icon of an app, or a stand-in.
    fn app_icon(&mut self, ui: &Ui, status: &Status, exe: &str, rect: Rect) {
        let key = exe.to_lowercase();
        if !self.icons.contains_key(&key) {
            if let Some(Some(art)) = status.icons.get(&key) {
                let image = ColorImage::from_rgba_premultiplied([art.size, art.size], &art.rgba);
                self.icons.insert(key.clone(), ui.ctx().load_texture(&key, image, SMOOTH));
            }
        }
        match self.icons.get(&key) {
            Some(t) => {
                ui.painter().image(t.id(), rect, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
            }
            None => icon(ui.painter(), rect.center(), icons::APP, rect.height(), pal().dim),
        }
    }

    fn meter(&self, target: Target, p: &Params) -> Meter {
        let i = match target {
            Target::Master => MASTER_METER,
            Target::Mic => MIC_METER,
            Target::Channel(id) => p.channels.iter().position(|c| c.id == id).unwrap_or(STREAM_METER),
            Target::Voice(id) => p.voices.iter().position(|v| v.id == id).map_or(STREAM_METER, |i| VOICE_METER + i),
        };
        self.meters[i]
    }

    fn toast(&mut self, ui: &Ui, c: &mut Config) {
        let now = ui.input(|i| i.time);
        self.notice.take_if(|n| n.until < now);
        let Some(n) = &self.notice else { return };
        let mut undo = false;
        Area::new(Id::unique("notice")).order(Order::Foreground).anchor(Align2::CENTER_BOTTOM, vec2(104.0, -20.0)).show(ui.ctx(), |ui| {
            let frame = Frame::new().fill(pal().window).stroke(Stroke::new(1.0, pal().edge)).corner_radius(rd(10.0));
            frame.shadow(ui.visuals().popup_shadow).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    glyph(ui, n.glyph, 18.0, pal().accent);
                    ui.add(Label::new(&n.text).extend());
                    if n.undo.is_some() {
                        undo = button(ui, icons::UNDO, "Undo", Look::Plain).clicked();
                    }
                });
            });
        });
        if undo {
            if let Some(r) = self.notice.take().and_then(|n| n.undo) {
                Self::put_back(c, r);
            }
        }
    }
}

const SMOOTH: TextureOptions = TextureOptions {
    magnification: TextureFilter::Linear,
    minification: TextureFilter::Linear,
    wrap_mode: TextureWrapMode::ClampToEdge,
    mipmap_mode: Some(TextureFilter::Linear),
};

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.draw(ui);
    }

    /// Also called while the window can't be seen.
    fn logic(&mut self, _ctx: &Context, _: &mut eframe::Frame) {
        #[cfg(windows)]
        if _ctx.input(|i| i.viewport().close_requested()) {
            crate::win::system::closing(_ctx.input(|i| i.viewport().clone()), self.state.peek(|c| c.close_to_tray));
        }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        // The mixer goes on in the tray, and with it the shortcuts.
        self.state.choosing_keys.store(false, Relaxed);
        self.state.shared.tap_source.store(NO_TAP, Relaxed);
        *LAST.lock().unwrap() = self.page;
        self.desk.holds.check(&self.state, |_| false);
        self.page = Page::Mixer;
        // Not inside `edit`, which would hold on to the settings meanwhile.
        let before = self.state.get();
        let mut c = before.clone();
        self.end_compare(&mut c);
        self.state.edit(|live| live.merge(c, &before));
        self.state.save(true);
    }
}

impl App {
    pub fn draw(&mut self, ui: &mut Ui) {
        let before = self.state.get();
        let mut c = before.clone();
        theme::wear(ui.ctx(), &c.looks);
        let status = self.state.status.lock().unwrap().clone();
        // Time really gone by, as there may have been a pause between frames.
        let dt = self.drawn.elapsed().as_secs_f32().min(1.0);
        self.drawn = Instant::now();
        let mut loud = false;
        for (i, m) in self.meters.iter_mut().enumerate() {
            let peak = self.state.shared.take_meter(i);
            loud |= peak > 1e-4;
            // What was loudest while nobody was looking is old news.
            m.feed(if dt < 1.0 { peak } else { 0.0 }, dt);
        }
        if loud {
            self.heard = self.drawn;
        }
        // Until the last bar and the spectrum have settled.
        let moving = self.heard.elapsed() < Duration::from_secs(5) || self.state.shared.deck.busy();
        // Nobody needs the spectrum anywhere else.
        self.state.shared.tap_source.store(if let Page::Channel(id) = self.page { id } else { NO_TAP }, Relaxed);
        if let Page::Channel(id) = self.page {
            if id != MIC && c.params.channel(id).is_none() && c.params.voice(id).is_none() {
                self.page = Page::Mixer;
            }
        }
        match self.page {
            Page::Sound(id) if c.sounds.sound(id).is_none() => self.page = Page::Soundboard,
            Page::Disguise(id) if c.params.disguise(id).is_none() => self.page = Page::Voices,
            _ => {}
        }
        self.let_go(ui);
        self.end_compare(&mut c);
        self.dropped_files(ui, &mut c);
        self.file_news(ui);
        if !c.guessed && !status.outputs.is_empty() {
            c.guessed = true;
            suggest(&mut c.devices, &status.outputs, &status.inputs, status.default_output.as_deref());
        }
        self.capture(ui, &mut c);
        // Before the page, so that the click that asks isn't taken for an answer.
        self.ask_about_card(ui, &mut c);
        self.moving_windows(ui, &c);

        Panel::left("rail")
            .exact_size(208.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(pal().rail).inner_margin(Margin::symmetric(12, 0)))
            .show(ui, |ui| self.rail(ui, &mut c, &status));
        CentralPanel::default().frame(Frame::new().fill(pal().back).inner_margin(Margin::same(20))).show(ui, |ui| match self.page {
            Page::Mixer => self.mixer(ui, &mut c, &status),
            Page::Channel(id) => self.channel(ui, &mut c, &status, id),
            Page::NewMic => self.new_mic(ui, &mut c, &status),
            Page::Soundboard => self.soundboard(ui, &mut c, &status),
            Page::Sound(id) => self.sound(ui, &mut c, &status, id),
            Page::Voices => self.voice_changer(ui, &mut c, &status),
            Page::Disguise(id) => self.disguise(ui, &mut c, &status, id),
            Page::Settings(tab) => self.settings(ui, &mut c, &status, tab),
        });
        self.toast(ui, &mut c);

        if c != before {
            // A shortcut or the audio side may have written meanwhile; only the
            // parts it owns are kept from there.
            self.state.edit(|live| live.merge(c, &before));
        }
        if std::mem::take(&mut self.starters) {
            self.state.add_starter_sounds();
        }
        #[cfg(windows)]
        let next = crate::win::pace::next(moving);
        #[cfg(not(windows))]
        let next = Some(Duration::from_millis(if moving { 33 } else { 500 }));
        if let Some(wait) = next {
            ui.ctx().request_repaint_after(wait);
        }
    }
}

/// How the window is drawn: with Direct3D, or else OpenGL.
pub fn window(viewport: ViewportBuilder, direct3d: bool) -> eframe::NativeOptions {
    let mut options = eframe::NativeOptions { viewport, renderer: eframe::Renderer::Glow, ..Default::default() };
    #[cfg(windows)]
    if direct3d {
        use eframe::egui_wgpu::WgpuSetup;
        options.renderer = eframe::Renderer::Wgpu;
        // On a laptop, the graphics chip that games don't use.
        if let WgpuSetup::CreateNew(new) = &mut options.wgpu_options.wgpu_setup {
            new.power_preference = wgpu::PowerPreference::LowPower;
            new.instance_descriptor.backends = wgpu::Backends::DX12;
            let usual = new.device_descriptor.clone();
            // The other setting reserves a few hundred MB in advance, for games.
            new.device_descriptor = Arc::new(move |a| wgpu::DeviceDescriptor { memory_hints: wgpu::MemoryHints::MemoryUsage, ..usual(a) });
        }
    }
    #[cfg(not(windows))]
    let _ = (direct3d, &mut options);
    options
}

/// The app's mark, for the window and wherever Windows can't use the exe's own.
pub fn app_mark() -> IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../../assets/icon/icon-128.png")).expect("the app's own icon is valid")
}

pub fn muted_mark() -> IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../../assets/icon/icon-muted-128.png")).expect("the app's own icon is valid")
}

/// What is about to be turned off, once that is confirmed.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Off {
    All,
    Mic,
}

fn card_wanted(c: &Config, key: CardKey) -> bool {
    c.cards.on && match key {
        CardKey::Mic => c.cards.mic,
        _ => true,
    }
}

/// Why there are no sound devices at all, if there aren't.
fn driver_problem(status: &Status) -> Option<String> {
    let again = "Until then the mixer needs a spare output. Run the SiR Audio installer again and leave \u{201c}Sound devices\u{201d} ticked.";
    match &status.driver {
        DriverState::Ready => None,
        DriverState::Missing => Some(format!("Not installed. {again}")),
        DriverState::Old(v) => Some(format!("The sound device driver on this PC ({v}) is too old. {again}")),
    }
}

impl App {
    /// Turns our device for the mic on, or asks whether to turn it off.
    fn switch_mic(&mut self, c: &mut Config, on: bool) {
        if on { c.cards.mic = true } else { self.turning_off = Some(Off::Mic) }
    }

    fn ask_about_card(&mut self, ui: &mut Ui, c: &mut Config) {
        let Some(which) = self.turning_off else { return };
        let (keep, stop) = if which == Off::Mic { ("Keep it on", "Turn it off") } else { ("Keep them on", "Turn them off") };
        let (title, text) = match which {
            Off::Mic => ("Turn SiR Mic off?", "It disappears from Windows. Discord, OBS and games that use it won't hear you until they get another microphone."),
            Off::All => ("Turn all of SiR Audio's sound devices off?", "SiR Game, SiR Mic and all others disappear from Windows, and the mixer needs a spare output instead. Apps that use them need another device."),
        };
        let mut answer = None;
        let shown = Modal::new(Id::unique("turning off")).show(ui.ctx(), |ui| {
            ui.set_width(400.0);
            heading(ui, icons::WARN, title, "", pal().warn, |_| {});
            ui.label(text);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if button(ui, "", keep, Look::Main).clicked() {
                    answer = Some(false);
                }
                if button(ui, icons::POWER, stop, Look::Plain).clicked() {
                    answer = Some(true);
                }
            });
        });
        if shown.should_close() {
            answer = answer.or(Some(false));
        }
        if let Some(off) = answer {
            match which {
                Off::Mic if off => c.cards.mic = false,
                Off::All if off => c.cards.on = false,
                _ => {}
            }
            self.turning_off = None;
        }
    }
}

/// How one of our sound devices is doing.
fn card_line(ui: &mut Ui, c: &Config, status: &Status, key: CardKey) {
    let name = c.wanted_cards().into_iter().find(|w| w.0 == key).map(|w| w.1).unwrap_or_default();
    let (glyph, color, text) = if !c.cards.on {
        (icons::INFO, pal().dim, "Sound devices are turned off in Settings.".into())
    } else if !card_wanted(c, key) {
        (icons::WARN, pal().warn, "Turned off. You can turn it on again on the Mic page.".into())
    } else if let Some(p) = driver_problem(status) {
        (icons::INFO, pal().dim, p)
    } else if !c.running {
        (icons::INFO, pal().dim, format!("{name} is in Windows while the mixer is on."))
    } else {
        match status.cards.get(&key) {
            Some(CardState::On) => (icons::CHECK, pal().live, format!("In Windows as {name}")),
            Some(CardState::Lost) => (icons::WARN, pal().warn, format!("{name} is gone from Windows. Bringing it back\u{2026}")),
            Some(CardState::TurnedOff) => (icons::WARN, pal().warn, format!("{name} is turned off in Windows' sound settings.")),
            Some(CardState::Failed(why)) => (icons::WARN, pal().warn, format!("Windows didn't take {name}. The mixer works without it. {why}")),
            _ => (icons::INFO, pal().dim, format!("Adding {name} to Windows\u{2026}")),
        }
    };
    widgets::glyph(ui, glyph, 15.0, color);
    ui.add(Label::new(RichText::new(text).size(13.5).color(if color == pal().live { pal().text } else { color })).truncate());
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Window {
        ctx: Context,
        app: App,
        state: Arc<State>,
        size: Vec2,
        time: f64,
        copied: Vec<String>,
        /// The last picture, from back to front.
        shapes: Vec<Shape>,
    }

    impl Window {
        fn new(channels: usize, size: Vec2) -> Self {
            let state = State::new(crate::demo::config(channels, true), None);
            crate::demo::fill_status(&state);
            let ctx = Context::default();
            let app = App::new(&ctx, state.clone());
            Self { ctx, app, state, size, time: 0.0, copied: Vec::new(), shapes: Vec::new() }
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.time += 0.05;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                time: Some(self.time),
                focused: true,
                events,
                ..Default::default()
            };
            let app = &mut self.app;
            let out = self.ctx.run_ui(input, |ui| app.draw(ui));
            fn flat(shape: Shape, to: &mut Vec<Shape>) {
                if let Shape::Vec(all) = shape { all.into_iter().for_each(|s| flat(s, to)) } else { to.push(shape) }
            }
            self.shapes.clear();
            out.shapes.into_iter().for_each(|s| flat(s.shape, &mut self.shapes));
            self.copied.extend(out.platform_output.commands.into_iter().filter_map(|c| if let OutputCommand::CopyText(t) = c { Some(t) } else { None }));
        }

        fn button(&mut self, at: Pos2, pressed: bool) {
            self.frame(vec![Event::PointerMoved(at)]);
            self.frame(vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() }]);
        }

        fn click(&mut self, at: Pos2) {
            self.button(at, true);
            self.button(at, false);
            self.frame(vec![]);
        }

        fn drag(&mut self, from: Pos2, to: Pos2) {
            self.button(from, true);
            for i in 1..=5 {
                self.frame(vec![Event::PointerMoved(from + (to - from) * (i as f32 / 5.0))]);
            }
            self.button(to, false);
            self.frame(vec![]);
        }

        /// The middle of a text, wherever it is by now.
        fn text(&self, what: &str) -> Option<Pos2> {
            self.shapes.iter().find_map(|s| if let Shape::Text(t) = s { (t.galley.text() == what).then(|| t.visual_bounding_rect().center()) } else { None })
        }

        fn names(&self) -> Vec<ChannelId> {
            self.state.peek(|c| c.params.channels.iter().map(|c| c.id).collect())
        }
    }

    #[test]
    fn every_page_draws_at_any_size_with_any_number_of_channels() {
        for channels in [0, 1, 4, MAX_CHANNELS] {
            for size in [vec2(980.0, 660.0), vec2(2400.0, 1300.0), vec2(500.0, 300.0)] {
                let mut w = Window::new(channels, size);
                w.state.edit(crate::demo::play_things);
                for stream in [false, true] {
                    w.state.edit(|c| c.params.streamer_mode = stream);
                    let tabs = [Tab::General, Tab::Devices, Tab::Appearance, Tab::Shortcuts, Tab::Dashboard].map(Page::Settings);
                    for page in [Page::Mixer, Page::Channel(MIC), Page::Channel(GAME), Page::Soundboard, Page::Sound(2), Page::Voices, Page::Disguise(1000), Page::Disguise(3)].into_iter().chain(tabs) {
                        w.app.page = page;
                        (0..3).for_each(|_| w.frame(vec![]));
                    }
                }
            }
        }
    }

    #[test]
    fn every_page_draws_in_every_look() {
        use crate::looks::*;
        let mut w = Window::new(6, vec2(1000.0, 700.0));
        w.state.edit(crate::demo::play_things);
        for (i, theme) in Theme::ALL.iter().enumerate() {
            for (n, style) in Style::ALL.iter().enumerate() {
                let looks = Looks { theme: *theme, style: *style, icons: IconSet::ALL[(i + n) % 5], bars: Bars::ALL[(i + n) % 5], eq: EqLook::ALL[(i + n) % 5], accent: None };
                w.state.edit(|c| c.looks = looks);
                for page in [Page::Mixer, Page::Channel(MIC), Page::Channel(GAME), Page::Soundboard, Page::Sound(2), Page::Voices, Page::Disguise(1000), Page::Settings(Tab::Appearance), Page::Settings(Tab::General)] {
                    w.app.page = page;
                    (0..2).for_each(|_| w.frame(vec![]));
                }
                assert_eq!(w.state.get().looks, looks);
            }
        }
    }

    fn sounds(w: &Window) -> Vec<SoundId> {
        w.state.peek(|c| c.sounds.boards[0].sounds.iter().map(|s| s.id).collect())
    }

    #[test]
    fn sounds_are_played_moved_and_brought_back() {
        let mut w = Window::new(4, vec2(1240.0, 800.0));
        w.state.edit(crate::demo::play_things);
        w.app.page = Page::Soundboard;
        (0..3).for_each(|_| w.frame(vec![]));
        let first = sounds(&w);
        w.drag(pos2(300.0, 200.0), pos2(640.0, 215.0));
        assert_eq!(sounds(&w)[..3], [first[1], first[2], first[0]]);
        // Onto the tab of another board.
        (0..10).for_each(|_| w.frame(vec![]));
        w.drag(pos2(300.0, 200.0), pos2(370.0, 94.0));
        assert_eq!(sounds(&w)[..2], [first[2], first[0]]);
        assert_eq!(w.state.peek(|c| c.sounds.boards[1].sounds[0].id), first[1]);
        w.app.desk.board = 0;
        (0..10).for_each(|_| w.frame(vec![]));

        // Without a running mixer there is a word about it and nothing else.
        w.state.status.lock().unwrap().live = false;
        w.click(pos2(300.0, 200.0));
        assert!(w.app.notice.take().unwrap().text.contains("mixer"));
        w.state.status.lock().unwrap().live = true;
        w.click(pos2(300.0, 200.0));
        assert!(w.app.notice.is_none());

        // Taken away with its shortcut, and brought back with it.
        let id = first[0];
        let keys = w.state.peek(|c| c.hotkey(Action::Play(id)));
        assert!(keys.is_some());
        let mut ctx = Context::default();
        std::mem::swap(&mut ctx, &mut w.ctx);
        let (app, state) = (&mut w.app, w.state.clone());
        let _ = ctx.run_ui(RawInput::default(), |ui| {
            let mut c = state.get();
            app.remove_sound(ui, &mut c, id);
            assert!(c.sounds.sound(id).is_none() && c.hotkey(Action::Play(id)).is_none() && c.sounds.gone.len() == 1);
            App::put_back(&mut c, app.notice.take().unwrap().undo.unwrap());
            assert!(c.sounds == state.get().sounds && c.hotkey(Action::Play(id)) == keys, "as if nothing had happened");
            app.remove_board(ui, &mut c, 1);
            assert_eq!(c.sounds.boards.len(), 3);
            App::put_back(&mut c, app.notice.take().unwrap().undo.unwrap());
            assert!(c.sounds == state.get().sounds);
            assert_eq!(c.hotkeys.len(), state.get().hotkeys.len());
        });
    }

    #[test]
    fn a_voice_is_made_compared_and_undone() {
        let mut w = Window::new(4, vec2(1240.0, 1500.0));
        w.state.edit(crate::demo::play_things);
        w.app.page = Page::Disguise(1000);
        (0..3).for_each(|_| w.frame(vec![]));
        let pitch = |w: &Window| w.state.peek(|c| c.params.disguise(1000).unwrap().fx.pitch);
        let old = pitch(&w);
        w.click(pos2(590.0, 240.0));
        let new = pitch(&w);
        assert!(new > 10.0, "{new}");
        // The one from before, for the ears only.
        w.click(pos2(366.0, 114.0));
        assert_eq!(pitch(&w), old);
        w.click(pos2(420.0, 240.0));
        assert_eq!(pitch(&w), old, "nothing moves meanwhile");
        w.click(pos2(474.0, 114.0));
        assert_eq!(pitch(&w), new);
        // Leaving in the middle keeps the new one.
        w.click(pos2(366.0, 114.0));
        w.click(pos2(100.0, 86.0));
        assert_eq!((w.app.page, pitch(&w)), (Page::Mixer, new));
        // Ready-made ones can't be changed, whatever is clicked.
        let before = w.state.get();
        w.app.page = Page::Disguise(3);
        (0..3).for_each(|_| w.frame(vec![]));
        for y in (150..1000).step_by(21) {
            w.click(pos2(590.0, y as f32));
        }
        assert!(w.state.get().params.disguises == before.params.disguises);
        // One click puts a voice on, the next takes it off.
        w.app.page = Page::Voices;
        (0..3).for_each(|_| w.frame(vec![]));
        w.click(pos2(300.0, 390.0));
        assert_eq!(w.state.peek(|c| c.params.mic.worn), crate::disguises::Worn { on: true, id: 1 });
        w.click(pos2(300.0, 390.0));
        assert!(!w.state.peek(|c| c.params.mic.worn.on));
    }

    #[test]
    fn mic_and_master_wear_what_was_chosen_everywhere() {
        let mut p = Params::default();
        // Settings from before there was a choice.
        let mut old = serde_json::to_value(&p).unwrap();
        old.as_object_mut().unwrap().retain(|k, _| !k.ends_with("_mark"));
        assert!(serde_json::from_value::<Params>(old).unwrap() == p);
        assert_eq!(look(Target::Mic, &p), (icons::MIC, pal().mic));
        assert_eq!(look(Target::Master, &p), (icons::OUTPUT, pal().master));
        p.mic_mark = Mark { icon: Some("cat".into()), color: Some(COLORS[1]) };
        p.master_mark.color = Some(COLORS[2]);
        let p: Params = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(look(Target::Mic, &p), (icons::channel("cat"), rgb(COLORS[1])));
        assert_eq!(look(Target::Master, &p), (icons::OUTPUT, rgb(COLORS[2])));
    }

    #[test]
    fn the_whole_address_is_copied() {
        let mut w = Window::new(4, vec2(1240.0, 800.0));
        w.state.edit(|c| c.dashboard.on = true);
        w.state.remote.pretend(crate::remote::Report::Open(vec!["192.168.1.20:47800".parse().unwrap()]));
        w.app.page = Page::Settings(Tab::Dashboard);
        (0..3).for_each(|_| w.frame(vec![]));
        w.click(pos2(484.0, 158.0));
        assert_eq!(w.copied, ["http://192.168.1.20:47800"]);
    }

    #[test]
    fn a_place_for_the_volume_display_can_be_chosen() {
        let mut w = Window::new(4, vec2(1240.0, 800.0));
        w.size.y = 1700.0;
        w.app.page = Page::Settings(Tab::Appearance);
        (0..3).for_each(|_| w.frame(vec![]));
        w.click(pos2(437.0, 1350.0));
        assert_eq!(w.state.peek(|c| c.popup.spot), Spot::At(2, 0));
        // Kept with the settings, and older settings get the usual place.
        let c: Config = serde_json::from_str(&serde_json::to_string(&w.state.get()).unwrap()).unwrap();
        assert_eq!(c.popup.spot, Spot::At(2, 0));
        let c: Config = serde_json::from_str("{}").unwrap();
        assert!(c.popup == VolumePopup::default() && c.check_updates);
    }

    #[test]
    fn the_mic_picker_changes_the_mic() {
        let mut w = Window::new(4, vec2(1240.0, 800.0));
        w.app.page = Page::Channel(MIC);
        (0..3).for_each(|_| w.frame(vec![]));
        w.click(pos2(251.0, 44.0));
        (0..3).for_each(|_| w.frame(vec![]));
        w.click(pos2(294.0, 118.0));
        assert_eq!(w.state.peek(|c| c.params.mic_mark.color), Some(COLORS[1]));
        // Muted keeps its own sign and colour, whatever was chosen.
        w.state.edit(|c| c.params.mic.out.mute = true);
        #[cfg(windows)]
        assert_eq!(w.state.edit(|c| crate::win::system::reading(Action::Mute(Target::Mic), &mut c.params)).icon, icons::MIC_MUTED);
    }

    #[test]
    fn single_keys_are_only_accepted_where_they_do_no_harm() {
        let mut w = Window::new(4, vec2(1240.0, 800.0));
        let up = Action::Up(Target::Master);
        let key = |key| Hotkey { ctrl: false, alt: false, shift: false, key };
        // As Windows reports them, which is how the number pad is recognised.
        w.state.status.lock().unwrap().hears_keys = true;
        for (code, fine) in [(0x41, false), (0x20, false), (0x35, false), (0xBB, false), (0x6B, true), (0x65, true), (0x7C, true), (0xAF, true)] {
            w.state.edit(|c| c.bind(up, None));
            w.app.capturing = Some(up);
            w.state.status.lock().unwrap().pressed = Some(key(code));
            w.frame(vec![]);
            assert_eq!(w.state.get().hotkey(up), fine.then_some(key(code)), "{code:#x}");
            assert_eq!(w.app.capturing.is_none(), fine);
        }
    }

    #[test]
    fn drawing_changes_no_settings() {
        let mut w = Window::new(6, vec2(1240.0, 800.0));
        w.state.edit(crate::demo::play_things);
        let before = w.state.get();
        for page in [Page::Mixer, Page::Soundboard, Page::Sound(2), Page::Voices, Page::Disguise(1000), Page::Disguise(3), Page::Channel(CHAT), Page::Channel(MIC), Page::Settings(Tab::General), Page::Settings(Tab::Devices), Page::Settings(Tab::Appearance), Page::Settings(Tab::Shortcuts)] {
            w.app.page = page;
            (0..4).for_each(|_| w.frame(vec![]));
        }
        assert!(w.state.get() == before);
    }

    #[test]
    fn channels_are_reordered_by_dragging_and_removal_can_be_undone() {
        let mut w = Window::new(4, vec2(1240.0, 800.0));
        (0..4).for_each(|_| w.frame(vec![]));
        let width = 146.0;
        let head = |i: usize| pos2(228.0 + width * (i as f32 + 0.4), 130.0);
        
        // Past the middle of the third strip.
        w.drag(head(0), head(2) + vec2(60.0, 0.0));
        assert_eq!(w.names(), [CHAT, MEDIA, GAME, AUX], "{:?}", w.ctx.input(|i| i.pointer.interact_pos()));
        let before = w.state.get();
        let ctx = w.ctx.clone();
        let mut c = before.clone();
        let _ = ctx.run_ui(RawInput::default(), |ui| {
            if c.params.channels.len() == 4 {
                w.app.remove_channel(ui, &mut c, CHAT);
            }
        });
        assert_eq!(c.params.channels.len(), 3);
        App::put_back(&mut c, w.app.notice.take().unwrap().undo.unwrap());
        c.hotkeys.sort_by_key(|h| h.1.key);
        let mut want = before;
        want.hotkeys.sort_by_key(|h| h.1.key);
        assert!(c == want);
    }

    #[test]
    fn shortcuts_are_captured_and_conflicts_wait_for_an_answer() {
        let mut w = Window::new(4, vec2(1240.0, 800.0));
        let press = |key, ctrl| {
            let modifiers = Modifiers { ctrl, shift: ctrl, command: ctrl, ..Default::default() };
            Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
        };
        let up = Action::Up(Target::Channel(AUX));
        w.app.capturing = Some(up);
        w.frame(vec![press(Key::K, false)]);
        assert_eq!((w.state.get().hotkey(up), w.app.capturing), (None, Some(up)), "a bare letter must be refused");
        assert!(w.state.choosing_keys.load(Relaxed));
        w.frame(vec![press(Key::K, true)]);
        w.frame(vec![]);
        assert_eq!(w.state.get().hotkey(up).unwrap().key, 0x4B);
        assert!(!w.state.choosing_keys.load(Relaxed));
        // Taken by "mute mic" in the demo settings.
        w.app.capturing = Some(up);
        w.frame(vec![press(Key::M, true)]);
        assert_eq!(w.state.get().hotkey(up).unwrap().key, 0x4B);
        assert_eq!(w.app.conflict.unwrap().2, Action::Mute(Target::Mic));
        // The question needs a frame to appear before it can be dismissed.
        w.frame(vec![]);
        w.frame(vec![press(Key::Escape, false)]);
        assert!(w.app.conflict.is_none());
        assert!(w.state.get().hotkey(Action::Mute(Target::Mic)).is_some());
    }

    #[test]
    fn switching_the_mic_off_lasts() {
        let mut w = Window::new(4, vec2(1240.0, 800.0));
        w.state.edit(|c| (c.devices, c.guessed) = (Devices::default(), false));
        w.frame(vec![]);
        assert!(w.state.get().devices.mic.is_some(), "the first guess");
        w.state.edit(|c| c.devices.mic = None);
        (0..5).for_each(|_| w.frame(vec![]));
        assert!(w.state.get().devices.mic.is_none());
    }

    /// Apps lose their microphone with it, so one stray click isn't enough.
    #[test]
    fn turning_sir_mic_off_takes_an_answer() {
        let mut w = Window::new(4, vec2(1240.0, 1300.0));
        w.state.status.lock().unwrap().driver = DriverState::Ready;
        w.app.page = Page::Settings(Tab::Devices);
        (0..4).for_each(|_| w.frame(vec![]));
        let mic = |w: &Window| w.state.peek(|c| (c.cards.on, c.cards.mic));
        // Its switch and that of the stream mix were here once.
        for y in [779.0, 815.0] {
            w.click(pos2(1184.0, y));
            assert_eq!((mic(&w), w.app.turning_off), ((true, true), None));
            w.frame(vec![Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
        }
        w.app.page = Page::Channel(MIC);
        w.size.y = 2300.0;
        (0..4).for_each(|_| w.frame(vec![]));
        let off = w.text("Turn off\u{2026}").expect("the button on the Mic page");
        w.click(off);
        assert_eq!((mic(&w), w.app.turning_off), ((true, true), Some(Off::Mic)));
        w.frame(vec![Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
        (0..3).for_each(|_| w.frame(vec![]));
        assert_eq!((mic(&w), w.app.turning_off), ((true, true), None));
        w.click(off);
        (0..3).for_each(|_| w.frame(vec![]));
        let sure = w.text("Turn it off").expect("the question");
        w.click(sure);
        assert_eq!((mic(&w), w.app.turning_off), ((true, false), None));
        // Back again, from the mixer and from its page.
        for page in [Page::Mixer, Page::Channel(MIC)] {
            w.state.edit(|c| c.cards.mic = false);
            w.app.page = page;
            (0..4).for_each(|_| w.frame(vec![]));
            let on = w.text("Turn it on").expect("a way back");
            w.click(on);
            assert_eq!((mic(&w), w.app.turning_off), ((true, true), None));
        }
        w.app.page = Page::Settings(Tab::Devices);
        w.size.y = 1300.0;
        (0..4).for_each(|_| w.frame(vec![]));
        w.click(pos2(1184.0, 378.0));
        assert_eq!((mic(&w), w.app.turning_off), ((true, true), Some(Off::All)));
    }

    #[test]
    fn settings_are_imported_only_after_a_look() {
        use crate::backup::{pretend, Stage};
        let mut w = Window::new(4, vec2(1240.0, 1100.0));
        w.app.page = Page::Settings(Tab::General);
        (0..4).for_each(|_| w.frame(vec![]));
        let before = w.state.get();
        pretend(&w.state);
        (0..4).for_each(|_| w.frame(vec![]));
        assert!(w.state.get() == before && matches!(w.state.moving.stage(), Stage::Ready(_)));
        w.frame(vec![Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]);
        (0..3).for_each(|_| w.frame(vec![]));
        assert!(w.state.get() == before && matches!(w.state.moving.stage(), Stage::Idle));
    }

    /// The mic and Master have a background of their own, that once covered the
    /// line before them.
    #[test]
    fn a_line_between_all_neighbours_in_the_mixer() {
        use crate::looks::*;
        for (channels, mics, width) in [(6, 0, 1240.0), (4, 2, 1240.0), (6, 0, 1373.0), (12, 3, 980.0)] {
            let mut w = Window::new(channels, vec2(width, 800.0));
            w.state.edit(|c| { crate::demo::add_mics(&mut c.params, mics); });
            let n = w.state.peek(|c| c.params.strips().len());
            for turn in 0..n + Theme::ALL.len() + Style::ALL.len() {
                w.state.edit(|c| {
                    if turn < n {
                        c.params.move_strip(Target::Mic, turn);
                        c.params.move_strip(Target::Master, (turn * 5 + 2) % n);
                    } else {
                        c.looks.theme = Theme::ALL[turn % Theme::ALL.len()];
                        c.looks.style = Style::ALL[turn % Style::ALL.len()];
                    }
                });
                // Until everything slid into its place.
                (0..8).for_each(|_| w.frame(vec![]));
                let line = pal().line;
                assert_ne!(line, pal().fixed);
                let tall: Vec<(usize, f32)> = w.shapes.iter().enumerate().filter_map(|(i, s)| match s {
                    Shape::LineSegment { points: [a, b], stroke } if a.x == b.x && (b.y - a.y).abs() > 400.0 && stroke.color == line => Some((i, a.x)),
                    _ => None,
                }).collect();
                let mut xs: Vec<f32> = tall.iter().map(|l| l.1).collect();
                xs.sort_by(f32::total_cmp);
                // All but the last have one, as far apart as the strips are. Those
                // that are scrolled out of view aren't drawn.
                let seen = n.min(((width - 214.0) / (xs[1] - xs[0])) as usize);
                assert!(xs.len() >= seen - 1, "{} lines for {seen}, turn {turn}", xs.len());
                assert!(xs.windows(3).all(|x| (x[1] - x[0] - (x[2] - x[1])).abs() < 0.1), "{xs:?}");
                for (i, x) in tall {
                    let covered = w.shapes[i..].iter().any(|s| matches!(s, Shape::Rect(r) if r.fill.a() > 0 && r.rect.height() > 400.0 && r.rect.x_range().expand(0.5).contains(x)));
                    assert!(!covered, "the line at {x} is covered, turn {turn}");
                }
            }
        }
    }

    /// Master and the mic move like the channels do.
    #[test]
    fn master_and_mic_are_moved_by_dragging() {
        let mut w = Window::new(4, vec2(1240.0, 800.0));
        (0..4).for_each(|_| w.frame(vec![]));
        w.drag(pos2(1137.0, 112.0), pos2(300.0, 300.0));
        assert_eq!(w.state.peek(|c| c.params.strips())[0], Target::Master);
        (0..4).for_each(|_| w.frame(vec![]));
        // Now last, where Master was.
        w.drag(pos2(1137.0, 112.0), pos2(480.0, 300.0));
        assert_eq!(w.state.peek(|c| c.params.strips())[..3], [Target::Master, Target::Mic, Target::Channel(GAME)]);
        assert_eq!(w.names(), [GAME, CHAT, MEDIA, AUX]);
    }

    #[test]
    fn clicking_add_makes_a_channel_and_opens_it() {
        let mut w = Window::new(3, vec2(1240.0, 800.0));
        (0..4).for_each(|_| w.frame(vec![]));
        w.click(pos2(444.0, 43.0));
        assert_eq!(w.names().len(), 4);
        assert_eq!(w.app.page, Page::Channel(*w.names().last().unwrap()));
    }
}
