//! The soundboard, and the page of one sound with its wave.
use super::mixer::{dragging, dropped, ghost, over, place};
use super::*;
use crate::sounds::{pcm::Pcm, Board, Play, Route, Sound, SoundId, FADE, GAIN, SHORTEST};
use std::path::PathBuf;

/// What a pad and a board are dragged as.
struct DraggedSound(SoundId);
struct DraggedBoard(u32);

const PAD: Vec2 = vec2(150.0, 104.0);

/// The wave of the sound that is open, so that it isn't worked out every frame.
#[derive(Default)]
pub(super) struct Wave {
    file: String,
    points: Vec<f32>,
    done: bool,
    looked: Option<Instant>,
    data: Option<Arc<Pcm>>,
    /// The part that is shown, in milliseconds.
    view: (f32, f32),
    /// What of it is being dragged.
    held: Option<Edge>,
    /// Where it is being listened to from, if not from the start.
    from: Option<u32>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Edge {
    Start,
    End,
}

/// What belongs to the soundboard's pages and isn't a setting.
#[derive(Default)]
pub(super) struct Desk {
    pub board: u32,
    search: String,
    pub wave: Wave,
    pub holds: crate::press::Holds<SoundId>,
    /// The pad under the pressed button.
    pressed: Option<SoundId>,
    /// The board whose name is being typed.
    renaming: Option<u32>,
}

pub fn clock(ms: u32) -> String {
    let s = ms as f32 / 1000.0;
    if s < 60.0 { format!("{s:.1} s") } else { format!("{}:{:04.1}", ms / 60_000, s % 60.0) }
}

/// Length for a pad: short, and without tenths once they don't matter.
fn length(s: &Sound) -> String {
    let t = s.seconds();
    if t < 10.0 { format!("{t:.1} s") } else if t < 60.0 { format!("{t:.0} s") } else { format!("{}:{:02}", t as u32 / 60, t as u32 % 60) }
}

fn play_glyph(p: Play) -> &'static str {
    match p {
        Play::Once => icons::PLAY,
        Play::Restart => icons::UNDO,
        Play::Toggle => icons::STOP,
        Play::Hold => icons::KEYS,
        Play::Overlap => icons::COPY,
    }
}

/// Who hears a sound: SiR Mic, added mics, yourself, the stream.
fn route(ui: &mut Ui, to: &mut Route, p: &Params, color: Color32) {
    switch_row(ui, &mut to.mic, color, "Into SiR Mic, for everyone who hears it");
    for v in &p.voices {
        let mut on = to.mics.contains(&v.id);
        if switch_row(ui, &mut on, color, &format!("Into SiR {}", v.name)) {
            to.mics.retain(|m| *m != v.id);
            if on {
                to.mics.push(v.id);
            }
        }
    }
    switch_row(ui, &mut to.me, color, "To you");
    if p.streamer_mode {
        switch_row(ui, &mut to.stream, color, "Into the stream mix");
    }
}

impl App {
    /// Ends what was held with the mouse, wherever it was let go.
    pub(super) fn let_go(&mut self, ui: &Ui) {
        if !ui.input(|i| i.pointer.primary_down() && i.focused) {
            self.desk.pressed = None;
        }
        let held = self.desk.pressed;
        self.desk.holds.check(&self.state, |id| Some(*id) == held);
    }

    /// Files dropped on the window, wherever it is.
    pub(super) fn dropped_files(&mut self, ui: &Ui, c: &mut Config) {
        let files: Vec<PathBuf> = ui.input_mut(|i| std::mem::take(&mut i.raw.dropped_files)).into_iter().map(|f| f.path().to_path_buf()).filter(|p| p.is_absolute()).collect();
        if files.is_empty() {
            return;
        }
        let (voices, sounds): (Vec<_>, Vec<_>) = files.into_iter().partition(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("json") || e.eq_ignore_ascii_case("sirvoice")));
        for v in voices {
            self.state.import_voice(&v);
        }
        if !sounds.is_empty() {
            let board = self.board(c);
            self.state.import_sounds(sounds, board);
            if !matches!(self.page, Page::Soundboard | Page::Sound(_)) {
                self.page = Page::Soundboard;
            }
        }
    }

    /// What happened to files that were brought in.
    pub(super) fn file_news(&mut self, ui: &Ui) {
        for n in self.state.sounds.take_news() {
            let failed = !n.failed.is_empty();
            self.say(ui, if failed { icons::WARN } else { icons::CHECK }, n.words());
            if let (true, Some(n)) = (failed, &mut self.notice) {
                n.until += 6.0;
            }
        }
        let said = std::mem::take(&mut *self.state.said.lock().unwrap());
        for (good, text) in said {
            self.say(ui, if good { icons::CHECK } else { icons::WARN }, text);
        }
    }

    /// The board that is open. It may have been removed on another device.
    fn board(&mut self, c: &Config) -> u32 {
        if c.sounds.board(self.desk.board).is_none() {
            self.desk.board = c.sounds.boards.first().map_or(0, |b| b.id);
        }
        self.desk.board
    }

    fn choose_sounds(&self, board: u32) {
        #[cfg(windows)]
        {
            let state = self.state.clone();
            let kind = crate::win::pick::Kind { name: "Sounds (MP3, M4A, OGG, WAV, FLAC)", files: "*.mp3;*.m4a;*.aac;*.ogg;*.oga;*.opus;*.wav;*.flac" };
            crate::win::pick::open("Add sounds", kind, true, move |files| state.import_sounds(files, board));
        }
        #[cfg(not(windows))]
        let _ = board;
    }

    pub(super) fn soundboard(&mut self, ui: &mut Ui, c: &mut Config, status: &Status) {
        let board = self.board(c);
        let playing = self.state.shared.deck.playing();
        ui.spacing_mut().item_spacing = vec2(gap(), gap());
        ui.horizontal(|ui| {
            ui.set_height(44.0);
            ui.label(RichText::new("Soundboard").font(strong(24.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if button(ui, icons::ADD, "Add sounds", Look::Main).on_hover_text("MP3, M4A, OGG, WAV and FLAC. You can also drop files anywhere on this window.").clicked() {
                    self.choose_sounds(board);
                }
                let look = if playing.is_empty() { Look::Quiet } else { Look::Plain };
                if button(ui, icons::STOP, "Stop all", look).clicked() {
                    self.state.stop_sounds();
                }
                let w = (ui.available_width() - 8.0).clamp(90.0, 220.0);
                ui.add(TextEdit::singleline(&mut self.desk.search).hint_text("Search all boards").char_limit(40).desired_width(w - 16.0).margin(Margin::symmetric(8, 7)));
                if self.state.sounds.coming() > 0 {
                    ui.spinner();
                }
            });
        });
        let words = self.desk.search.trim().to_lowercase();
        if words.is_empty() {
            self.board_tabs(ui, c);
        }
        let hovering = ui.input(|i| !i.raw.hovered_files.is_empty());
        let area = ui.available_rect_before_wrap();
        ScrollArea::vertical().auto_shrink(false).id_salt(("board", board)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = gap();
            if !words.is_empty() {
                let found: Vec<Sound> = c.sounds.sounds().filter(|s| s.name.to_lowercase().contains(&words)).cloned().collect();
                if found.is_empty() {
                    ui.add_space(30.0);
                    ui.vertical_centered(|ui| ui.label(RichText::new("No sound is called that.").color(pal().dim)));
                }
                self.pads(ui, c, None, &found, &playing);
                return;
            }
            let sounds = c.sounds.board(board).map(|b| b.sounds.clone()).unwrap_or_default();
            if sounds.is_empty() {
                self.empty_board(ui, c, board);
            } else {
                self.pads(ui, c, Some(board), &sounds, &playing);
            }
            self.board_cards(ui, c, board);
            card(ui, |ui| {
                heading(ui, icons::KEYS, "Keyboard shortcuts", "Each sound can have its own: open it with the pencil. This one stops everything.", pal().accent, |_| {});
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Stop all sounds").color(pal().dim));
                    self.key_button(ui, c, status, Action::StopSounds, 220.0);
                });
            });
        });
        if hovering {
            place(ui, area.expand(6.0), rd(12.0), pal().accent, true);
            let p = ui.ctx().layer_painter(LayerId::new(Order::Tooltip, Id::unique("drop files")));
            let mid = area.center();
            p.rect_filled(Rect::from_center_size(mid, vec2(330.0, 56.0)), rd(10.0), pal().window);
            p.text(mid, Align2::CENTER_CENTER, "Let go to add these sounds", strong(17.0), pal().text);
        }
    }

    fn empty_board(&mut self, ui: &mut Ui, c: &mut Config, board: u32) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 230.0), Sense::hover());
        let b = rect.shrink(1.0);
        ui.painter().extend(Shape::dashed_line(&[b.left_top(), b.right_top(), b.right_bottom(), b.left_bottom(), b.left_top()], Stroke::new(1.0, pal().edge), 6.0, 5.0));
        let mut ui = ui.new_child(UiBuilder::new().max_rect(rect.shrink(16.0)).layout(Layout::top_down(Align::Center)));
        let ui = &mut ui;
        ui.add_space(20.0);
        glyph(ui, icons::BOARD, 40.0, pal().faint);
        ui.label(RichText::new("Drop sounds here").font(strong(18.0)));
        ui.label(RichText::new("MP3, M4A, OGG, WAV or FLAC. SiR Audio keeps its own copy, so you can move or delete the originals.").color(pal().dim));
        ui.add_space(8.0);
        let none = c.sounds.sounds().next().is_none();
        ui.horizontal(|ui| {
            let w = if none { 316.0 } else { 140.0 };
            ui.add_space((ui.available_width() - w).max(0.0) / 2.0);
            if button(ui, icons::FOLDER, "Choose files", Look::Main).clicked() {
                self.choose_sounds(board);
            }
            if none && button(ui, icons::DENOISE, "Add a few to try", Look::Plain).on_hover_text("Eight sounds made by SiR Audio itself, free to use anywhere.").clicked() {
                self.starters = true;
            }
        });
    }

    /// One tab for every board. Sounds and boards can be dropped on them.
    fn board_tabs(&mut self, ui: &mut Ui, c: &mut Config) {
        let mut act: Option<(u32, BoardDo)> = None;
        ScrollArea::horizontal().id_salt("boards").auto_shrink([false, true]).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for i in 0..c.sounds.boards.len() {
                    let (id, name) = (c.sounds.boards[i].id, c.sounds.boards[i].name.clone());
                    if self.desk.renaming == Some(id) {
                        let field = Id::unique(("board name", id));
                        let mut text = name.clone();
                        let r = ui.add(TextEdit::singleline(&mut text).id(field).char_limit(32).desired_width(150.0).margin(Margin::symmetric(8, 7)));
                        if std::mem::take(&mut self.naming) {
                            r.request_focus();
                            let mut s = text_edit::TextEditState::load(ui.ctx(), field).unwrap_or_default();
                            s.cursor.set_char_range(Some(text::CCursorRange::two(text::CCursor::new(0), text::CCursor::new(text.chars().count()))));
                            s.store(ui.ctx(), field);
                        } else if r.lost_focus() {
                            self.desk.renaming = None;
                            if text.trim().is_empty() {
                                text = "Sounds".into();
                            }
                        }
                        if text != name {
                            c.sounds.boards[i].name = text;
                        }
                        continue;
                    }
                    let on = self.desk.board == id;
                    let ink = if on { ink_on(pal().accent) } else { pal().dim };
                    let g = ui.painter().layout_no_wrap(name.clone(), strong(14.0), ink);
                    let more = if on { 26.0 } else { 0.0 };
                    let (rect, _) = ui.allocate_exact_size(vec2(g.size().x + 28.0 + more, 34.0), Sense::hover());
                    let r = ui.interact(rect, Id::unique(("board tab", id)), Sense::click_and_drag());
                    r.widget_info(|| WidgetInfo::selected(Role::Tab, true, on, &name));
                    let t = ui.ctx().animate_bool_responsive(r.id.with("on"), on);
                    let p = ui.painter();
                    p.rect_filled(rect, rd(8.0), surface(ui, &r, pal().panel).lerp_to_gamma(pal().accent, t));
                    p.galley(pos2(rect.left() + 14.0, rect.center().y - g.size().y / 2.0), g, ink);
                    ring(ui, &r, 8.0);
                    // A sound held over a tab opens it, to be put in its place there.
                    let sound = over::<DraggedSound>(ui, rect);
                    if sound && !on {
                        self.desk.board = id;
                    }
                    if dragging::<DraggedSound>(ui) || dragging::<DraggedBoard>(ui) {
                        place(ui, rect, rd(8.0), if on { pal().text } else { pal().accent }, sound || over::<DraggedBoard>(ui, rect));
                    }
                    if let Some(d) = dropped::<DraggedSound>(ui, rect) {
                        c.sounds.move_to(d.0, id, usize::MAX);
                    }
                    if let Some(d) = dropped::<DraggedBoard>(ui, rect) {
                        act = Some((d.0, BoardDo::Move(i)));
                    }
                    if r.drag_started() {
                        r.dnd_set_drag_payload(DraggedBoard(id));
                    }
                    if r.dragged() {
                        ghost(ui, r.id.with("ghost"), icons::BOARD, &name, pal().accent);
                    }
                    if r.clicked() {
                        self.desk.board = id;
                    }
                    if r.double_clicked() {
                        act = Some((id, BoardDo::Rename));
                    }
                    if on {
                        let at = Rect::from_center_size(pos2(rect.right() - 17.0, rect.center().y), Vec2::splat(24.0));
                        let m = ui.interact(at, r.id.with("more"), Sense::click());
                        m.widget_info(|| WidgetInfo::labeled(Role::Button, true, "More about this board"));
                        icon(ui.painter(), at.center(), icons::MORE, 17.0, ink);
                        Popup::menu(&m).show(|ui| {
                            menu_fit(ui, 170.0, []);
                            if menu_row(ui, icons::EDIT, "Rename", false).clicked() {
                                act = Some((id, BoardDo::Rename));
                            }
                            if menu_row(ui, icons::REMOVE, "Remove", false).clicked() {
                                act = Some((id, BoardDo::Remove));
                            }
                        });
                    }
                }
                if icon_button(ui, icons::ADD, "Add a board", 34.0).clicked() {
                    match c.sounds.add_board("New board") {
                        Some(id) => {
                            self.desk.board = id;
                            (self.desk.renaming, self.naming) = (Some(id), true);
                        }
                        None => self.say(ui, icons::INFO, format!("{} boards is the most there can be.", crate::sounds::MAX_BOARDS)),
                    }
                }
            });
        });
        match act {
            Some((id, BoardDo::Rename)) => (self.desk.renaming, self.naming) = (Some(id), true),
            Some((id, BoardDo::Move(to))) => c.sounds.move_board(id, to),
            Some((id, BoardDo::Remove)) => self.remove_board(ui, c, id),
            None => {}
        }
    }

    /// The sounds as buttons. On a board they can be put in another order.
    fn pads(&mut self, ui: &mut Ui, c: &mut Config, board: Option<u32>, sounds: &[Sound], playing: &[(SoundId, f32)]) {
        let space = 10.0;
        let full = ui.available_width();
        let across = (((full + space) / (PAD.x + space)) as usize).max(1);
        let size = vec2(((full + space) / across as f32 - space).floor(), PAD.y);
        let step = size + Vec2::splat(space);
        let rows = sounds.len().div_ceil(across);
        let (all, _) = ui.allocate_exact_size(vec2(full, rows as f32 * step.y - space), Sense::hover());

        // While one is dragged, the others already make room for it.
        let dragged = board.and(DragAndDrop::payload::<DraggedSound>(ui.ctx())).map(|d| d.0);
        let mut landing = None;
        if let (Some(id), Some(at)) = (dragged, ui.input(|i| i.pointer.interact_pos()).filter(|_| over::<DraggedSound>(ui, all.expand(space)))) {
            let cell = ((at - all.min) / step).max(Vec2::ZERO);
            let to = cell.y as usize * across + (cell.x as usize).min(across - 1);
            let from = sounds.iter().position(|s| s.id == id);
            let to = to.min(sounds.len() - from.is_some() as usize);
            landing = Some((from, to));
            if let (Some(b), true) = (board, dropped::<DraggedSound>(ui, all.expand(space)).is_some()) {
                c.sounds.move_to(id, b, to);
            }
        }
        let spot = |i: usize| Rect::from_min_size(all.min + vec2((i % across) as f32 * step.x, (i / across) as f32 * step.y), size);
        for (own, s) in sounds.iter().enumerate() {
            let i = match landing {
                Some((Some(from), to)) if own == from => to,
                Some((Some(from), to)) if own > from && own <= to => own - 1,
                Some((Some(from), to)) if own < from && own >= to => own + 1,
                _ => own,
            };
            let at = spot(i).min - all.min;
            let id = Id::unique(("pad place", s.id));
            let x = ui.ctx().animate_value_with_time(id.with("x"), at.x, 0.12);
            let y = ui.ctx().animate_value_with_time(id.with("y"), at.y, 0.12);
            let rect = Rect::from_min_size(all.min + vec2(x, y), size);
            let held = ui.ctx().is_being_dragged(Id::unique(("pad", s.id))) || ui.ctx().is_being_dragged(Id::unique(("pad grip", s.id)));
            if ui.is_rect_visible(rect) || held {
                self.pad(ui, rect, c, s, playing.iter().find(|p| p.0 == s.id).map(|p| p.1), board.is_some());
            }
            if dragged.is_some() {
                place(ui, rect, rd(10.0), pal().accent, dragged == Some(s.id));
            }
        }
    }

    fn pad(&mut self, ui: &mut Ui, rect: Rect, c: &mut Config, s: &Sound, at: Option<f32>, movable: bool) {
        let id = Id::unique(("pad", s.id));
        let hold = s.how == Play::Hold;
        // A held one plays from the moment it is touched, so it has a grip.
        let r = ui.interact(rect, id, if movable && !hold { Sense::click_and_drag() } else { Sense::click() });
        let on = at.is_some();
        r.widget_info(|| WidgetInfo::selected(Role::Button, true, on, format!("Play {}", s.name)));
        let color = rgb(s.color);
        let p = ui.painter();
        let t = ui.ctx().animate_bool_responsive(id.with("on"), on);
        let base = surface(ui, &r, pal().panel);
        p.rect_filled(rect, rd(10.0), base.lerp_to_gamma(pal().panel.lerp_to_gamma(color, 0.28), t));
        if let Some(k) = at {
            let mut part = rect;
            part.max.x = rect.left() + rect.width() * k;
            p.with_clip_rect(part).rect_filled(rect, rd(10.0), color.gamma_multiply(0.30));
        }
        p.rect_stroke(rect, rd(10.0), Stroke::new(1.0 + t, pal().card_edge.lerp_to_gamma(color, t.max(0.25))), StrokeKind::Inside);
        badge(p, rect.min + vec2(28.0, 28.0), 36.0, icons::channel(&s.icon), color);
        let name = Rect::from_min_max(pos2(rect.left() + 12.0, rect.top() + 50.0), pos2(rect.right() - 10.0, rect.top() + 72.0));
        let cut = line(p, name, Align::Min, &s.name, strong(14.5), pal().text);
        let keys = c.hotkey(Action::Play(s.id)).map(|k| keys_name(&k));
        let foot = Rect::from_min_max(pos2(name.left(), name.bottom()), pos2(name.right(), rect.bottom() - 8.0));
        let time = p.layout_no_wrap(length(s), plain(12.5), pal().dim);
        p.galley(pos2(foot.right() - time.size().x, foot.center().y - time.size().y / 2.0), time.clone(), pal().dim);
        let mut left = foot;
        left.max.x -= time.size().x + 6.0;
        if let Some(k) = keys {
            line(p, left, Align::Min, &k, plain(12.5), pal().dim);
        }
        let near = ui.rect_contains_pointer(rect) && !dragging::<DraggedSound>(ui);
        let mut signs = Vec::new();
        if s.repeat {
            signs.push(icons::LOOP);
        }
        if s.how != Play::default() {
            signs.push(play_glyph(s.how));
        }
        if !near {
            for (i, g) in signs.into_iter().enumerate() {
                icon(p, pos2(rect.right() - 18.0 - i as f32 * 20.0, rect.top() + 20.0), g, 15.0, pal().faint);
            }
        }
        ring(ui, &r, 10.0);

        if near || r.has_focus() {
            let edit = Rect::from_center_size(pos2(rect.right() - 20.0, rect.top() + 20.0), Vec2::splat(30.0));
            let e = ui.interact(edit, id.with("edit"), Sense::click());
            if icon_button_at(ui, edit, e, icons::EDIT, "Edit this sound").clicked() {
                self.page = Page::Sound(s.id);
                return;
            }
        }
        let mut grip = None;
        if movable && hold {
            let at = Rect::from_center_size(pos2(rect.right() - 48.0, rect.top() + 20.0), Vec2::splat(28.0));
            let g = ui.interact(at, Id::unique(("pad grip", s.id)), Sense::drag());
            if near || g.dragged() {
                icon(ui.painter(), at.center(), icons::LEAVE, 17.0, pal().dim);
            }
            grip = Some(g.on_hover_cursor(CursorIcon::Grab).on_hover_text("Drag to move"));
        }
        for d in [Some(&r), grip.as_ref()].into_iter().flatten() {
            if d.drag_started() {
                d.dnd_set_drag_payload(DraggedSound(s.id));
            }
            if d.dragged() && dragging::<DraggedSound>(ui) {
                ghost(ui, id.with("ghost"), icons::channel(&s.icon), &s.name, color);
            }
        }

        let begun = if hold {
            r.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed())
        } else {
            r.clicked()
        };
        if begun {
            self.desk.pressed = Some(s.id);
            if let Err(why) = self.desk.holds.press(s.id, Action::Play(s.id), &self.state) {
                self.say(ui, icons::INFO, why);
            }
        }
        r.context_menu(|ui| {
            menu_fit(ui, 170.0, []);
            if menu_row(ui, icons::EDIT, "Edit", false).clicked() {
                self.page = Page::Sound(s.id);
            }
            if menu_row(ui, icons::STOP, "Stop", false).clicked() {
                self.state.stop_sound(s.id);
            }
            if menu_row(ui, icons::COPY, "Duplicate", false).clicked() {
                c.sounds.duplicate(s.id);
            }
            if menu_row(ui, icons::REMOVE, "Remove", false).clicked() {
                self.remove_sound(ui, c, s.id);
            }
        });
        if cut {
            r.on_hover_text(&s.name);
        }
    }

    /// Under the pads: where they go and how loud, and what is the same for all.
    fn board_cards(&mut self, ui: &mut Ui, c: &mut Config, board: u32) {
        let color = pal().accent;
        let (p, b) = (&c.params, &mut *c.sounds);
        let name = b.board(board).map(|b| b.name.clone()).unwrap_or_default();
        let mut to = b.board(board).map(|b| b.to.clone()).unwrap_or_default();
        let before = to.clone();
        let to_ref = &mut to;
        let (others, me, even, duck, duck_db, through) = (&mut b.others, &mut b.me, &mut b.even, &mut b.duck, &mut b.duck_db, &mut b.through_mute);
        grid(ui, "board", 2, vec![
            Box::new(move |ui: &mut Ui| {
                heading(ui, icons::SEND, &format!("Where \u{201c}{name}\u{201d} plays"), "For every sound on this board, unless a sound has its own choice. Sounds skip noise cancellation, the gate and the voice changer.", color, |_| {});
                route(ui, to_ref, p, color);
            }) as Card,
            Box::new(move |ui| {
                heading(ui, icons::SOUND, "Volume of all sounds", "How loud they are for others and for you.", color, |_| {});
                slide(ui, "Others", others, range::PART, color, percent);
                slide(ui, "You", me, range::PART, color, percent);
                switch_row(ui, even, color, "Make all sounds equally loud");
            }),
            Box::new(move |ui| {
                feature(ui, icons::REDUCE, "Lower my voice", "Turns your voice down while a sound plays, and back up right after. It never touches your mic's own volume.", duck, color, |ui| {
                    slide(ui, "By", duck_db, crate::sounds::DUCK, color, |v| format!("{v:.0} dB"));
                });
            }),
            Box::new(move |ui| {
                feature(ui, icons::MIC_MUTED, "Play while muted", "Others hear sounds even while your mic is muted. Your voice stays muted.", through, color, |_| {});
            }),
        ]);
        if to != before {
            c.sounds.board_mut(board).into_iter().for_each(|b| b.to = to.clone());
        }
    }

    // ---- one sound ----

    pub(super) fn sound(&mut self, ui: &mut Ui, c: &mut Config, status: &Status, id: SoundId) {
        let Some(mut s) = c.sounds.sound(id).cloned() else { return };
        let before = s.clone();
        let color = rgb(s.color);
        let at = self.state.shared.deck.playing().into_iter().find(|p| p.0 == id).map(|p| p.1);
        let mut gone = false;
        ui.horizontal(|ui| {
            ui.set_height(48.0);
            if icon_button(ui, icons::LEFT, "Back to the soundboard", 34.0).clicked() {
                self.page = Page::Soundboard;
            }
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(46.0), Sense::hover());
            self.face_and_name(ui, ("sound", id), rect, (&mut s.name, &mut s.icon, &mut s.color), "Sound");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let more = icon_button(ui, icons::MORE, "More", 34.0);
                Popup::menu(&more).show(|ui| {
                    menu_fit(ui, 190.0, c.sounds.boards.iter().map(|b| b.name.as_str()));
                    if menu_row(ui, icons::COPY, "Duplicate", false).clicked() {
                        if let Some(new) = c.sounds.duplicate(id) {
                            self.page = Page::Sound(new);
                        }
                    }
                    if menu_row(ui, icons::REMOVE, "Remove", false).clicked() {
                        gone = true;
                    }
                    if c.sounds.boards.len() > 1 {
                        menu_heading(ui, "Move to");
                        let now = c.sounds.board_of(id).map(|b| b.id);
                        let boards: Vec<_> = c.sounds.boards.iter().map(|b| (b.id, b.name.clone())).collect();
                        for (b, name) in boards {
                            if menu_row(ui, icons::BOARD, &name, now == Some(b)).clicked() && now != Some(b) {
                                c.sounds.move_to(id, b, usize::MAX);
                                self.desk.board = b;
                            }
                        }
                    }
                });
                let tip = "As a press on its button would, for everyone who hears this board.";
                if button(ui, icons::BOARD, "Play for all", Look::Plain).on_hover_text(tip).clicked() {
                    // With what is on the page, not what was saved a moment ago.
                    self.desk.wave.from = None;
                    if let Err(why) = self.state.press_sound(id) {
                        self.say(ui, icons::INFO, why);
                    }
                }
                let (label, sign) = if at.is_some() { ("Stop", icons::STOP) } else { ("Listen", icons::PLAY) };
                if button(ui, sign, label, Look::Main).on_hover_text("Only you hear it.").clicked() {
                    if at.is_some() {
                        self.state.stop_sound(id);
                    } else {
                        self.desk.wave.from = None;
                        if let Err(why) = self.state.try_sound(&s, None) {
                            self.say(ui, icons::INFO, why);
                        }
                    }
                }
            });
        });
        if gone {
            self.remove_sound(ui, c, id);
            return;
        }
        ui.add_space(4.0);
        ScrollArea::vertical().auto_shrink(false).id_salt(("sound", id)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = gap();
            card(ui, |ui| self.wave(ui, &mut s, at, color));
            let p = &c.params;
            let board: Option<&Board> = c.sounds.board_of(id);
            let of_board = board.map(|b| (b.name.clone(), b.to.clone())).unwrap_or_default();
            let even = c.sounds.even;
            let (gain, how, repeat, to) = (&mut s.gain_db, &mut s.how, &mut s.repeat, &mut s.to);
            grid(ui, "sound", 2, vec![
                Box::new(move |ui: &mut Ui| {
                    heading(ui, icons::KEYS, "When you press it", how.about(), color, |_| {});
                    let w = ui.available_width();
                    let names: Vec<_> = Play::ALL.iter().map(|p| (*p, "", p.label())).collect();
                    segments(ui, how, &names[..3], w, color);
                    segments(ui, how, &names[3..], w, color);
                    switch_row(ui, repeat, color, "Repeat until it is stopped");
                }) as Card,
                Box::new(move |ui| {
                    heading(ui, icons::SOUND, "Volume", if even { "On top of making all sounds equally loud." } else { "Of this sound alone." }, color, |_| {});
                    // As on a fader: 100% is the sound as it is.
                    let mut level = height_of(*gain);
                    let range = height_of(*GAIN.start())..=height_of(*GAIN.end());
                    if slide_on(ui, "Volume", &mut level, Scale { range, log: false, rest: 1.0, room: 74.0, hint: "" }, color, percent) {
                        *gain = (400.0 * level.log10()).round() / 10.0;
                    }
                }),
                Box::new(move |ui| {
                    let mut own = to.is_some();
                    let hint = format!("Off: as the board \u{201c}{}\u{201d} says.", of_board.0);
                    feature(ui, icons::SEND, "Plays somewhere else", &hint, &mut own, color, |ui| {
                        let mut now = to.clone().unwrap_or(of_board.1.clone());
                        route(ui, &mut now, p, color);
                        if to.is_some() {
                            *to = Some(now);
                        }
                    });
                    if own != to.is_some() {
                        *to = own.then_some(of_board.1);
                    }
                }),
            ]);
            card(ui, |ui| {
                heading(ui, icons::KEYS, "Keyboard shortcut", "Works while you're in a game.", color, |_| {});
                ui.horizontal(|ui| self.key_button(ui, c, status, Action::Play(id), 230.0));
            });
        });
        if s != before {
            if let Some(live) = c.sounds.sound_mut(id) {
                *live = s;
            }
        }
    }

    /// The wave with its two ends, and the fades.
    fn wave(&mut self, ui: &mut Ui, s: &mut Sound, at: Option<f32>, color: Color32) {
        let long = s.ms.max(1) as f32;
        let w = &mut self.desk.wave;
        if w.file != s.file {
            *w = Wave { file: s.file.clone(), view: (0.0, long), ..Default::default() };
        }
        if !w.done && w.looked.is_none_or(|t| t.elapsed() > Duration::from_millis(250)) {
            w.looked = Some(Instant::now());
            let data = w.data.get_or_insert_with(|| self.state.sound_data(s));
            w.points = data.wave();
            w.done = data.ready() || data.failed();
            if w.done {
                // Not held for as long as the page is open.
                w.data = None;
            }
            ui.ctx().request_repaint_after(Duration::from_millis(260));
        }
        let (a, b) = s.part();
        ui.horizontal(|ui| {
            glyph(ui, icons::CUT, 20.0, color);
            ui.label(RichText::new("What plays").font(strong(15.5)));
            ui.add_space(6.0);
            ui.label(RichText::new(format!("{} of {}", clock(b - a), clock(s.ms))).color(pal().dim));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if (s.start > 0 || s.end.is_some()) && button(ui, icons::UNDO, "All of it", Look::Plain).clicked() {
                    (s.start, s.end) = (0, None);
                }
                ui.add(Label::new(RichText::new("Drag the two ends. Click to listen from there. Scroll to zoom.").size(13.0).color(pal().faint)).truncate());
            });
        });
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 170.0), Sense::click_and_drag());
        r.widget_info(|| WidgetInfo::labeled(Role::Slider, true, format!("Plays from {} to {}", clock(a), clock(b))));
        let w = &mut self.desk.wave;
        let least = (long / 2.0).min(400.0);
        if r.hovered() {
            let (scroll, side) = ui.input_mut(|i| {
                let d = i.smooth_scroll_delta;
                i.smooth_scroll_delta = Vec2::ZERO;
                (d.y, d.x)
            });
            if let (true, Some(m)) = (scroll != 0.0, r.hover_pos()) {
                let k = ((m.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
                let span = w.view.1 - w.view.0;
                let new = (span * (-scroll * 0.004).exp()).clamp(least, long);
                let from = (w.view.0 + (span - new) * k).clamp(0.0, long - new);
                w.view = (from, from + new);
            }
            if side != 0.0 {
                let span = w.view.1 - w.view.0;
                let from = (w.view.0 - side / rect.width() * span).clamp(0.0, long - span);
                w.view = (from, from + span);
            }
        }
        let (from, to) = w.view;
        let x = |ms: f32| rect.left() + (ms - from) / (to - from) * rect.width();
        let ms = |x: f32| (from + (x - rect.left()) / rect.width() * (to - from)).clamp(0.0, long);
        let near = |p: Pos2| {
            let (da, db) = ((p.x - x(a as f32)).abs(), (p.x - x(b as f32)).abs());
            if da.min(db) > 14.0 { None } else if da < db || (da == db && p.x < x(a as f32)) { Some(Edge::Start) } else { Some(Edge::End) }
        };
        if r.drag_started() {
            w.held = ui.input(|i| i.pointer.press_origin()).and_then(near);
        }
        if let (true, Some(p)) = (r.dragged(), r.interact_pointer_pos()) {
            let v = ms(p.x).round() as u32;
            match w.held {
                Some(Edge::Start) => s.start = v.min(b.saturating_sub(SHORTEST)),
                Some(Edge::End) => s.end = Some(v.max(a + SHORTEST).min(s.ms)).filter(|v| *v < s.ms),
                None => {}
            }
        }
        if r.drag_stopped() {
            w.held = None;
        }
        let mut listen = None;
        if r.clicked() {
            listen = r.interact_pointer_pos().map(|p| ms(p.x) as u32);
        }

        let p = ui.painter_at(rect);
        p.rect_filled(rect, rd(8.0), pal().well);
        let mid = rect.center().y;
        let most = w.points.iter().fold(0.05f32, |m, v| m.max(*v));
        let per = crate::sounds::pcm::POINTS as f32 / 1000.0;
        let (a, b) = s.part();
        let mut px = rect.left();
        while px < rect.right() {
            // The loudest of all that falls on these pixels.
            let (i, j) = ((ms(px) * per) as usize, (ms(px + 3.0) * per) as usize + 1);
            let v = w.points.get(i.min(w.points.len())..j.min(w.points.len())).unwrap_or_default().iter().fold(0.0f32, |m, v| m.max(*v)) / most;
            let t = ms(px);
            let inside = t >= a as f32 && t <= b as f32;
            let half = (v * (rect.height() / 2.0 - 12.0)).max(0.75);
            p.rect_filled(Rect::from_min_max(pos2(px, mid - half), pos2(px + 2.0, mid + half)), 1.0, if inside { color } else { pal().edge });
            px += 3.0;
        }
        let (xa, xb) = (x(a as f32), x(b as f32));
        for shade in [Rect::from_min_max(rect.min, pos2(xa, rect.bottom())), Rect::from_min_max(pos2(xb, rect.top()), rect.max)] {
            if shade.width() > 0.0 {
                p.rect_filled(shade, 0.0, pal().well.gamma_multiply(0.6));
            }
        }
        // How it comes in and goes.
        let line_at = Stroke::new(1.5, pal().text.gamma_multiply(0.55));
        if s.fade_in > 0 {
            p.line_segment([pos2(xa, rect.bottom() - 8.0), pos2(x((a + s.fade_in).min(b) as f32), rect.top() + 8.0)], line_at);
        }
        if s.fade_out > 0 {
            p.line_segment([pos2(x(b.saturating_sub(s.fade_out).max(a) as f32), rect.top() + 8.0), pos2(xb, rect.bottom() - 8.0)], line_at);
        }
        let hot = w.held.or(r.hover_pos().and_then(near));
        for (edge, x) in [(Edge::Start, xa), (Edge::End, xb)] {
            let c = if hot == Some(edge) { pal().text } else { color };
            p.vline(x, rect.y_range(), Stroke::new(2.0, c));
            let knob = Rect::from_center_size(pos2(x.clamp(rect.left() + 5.0, rect.right() - 5.0), mid), vec2(10.0, 34.0));
            p.rect(knob, rd(4.0), c, Stroke::new(1.0, pal().well), StrokeKind::Outside);
        }
        if let Some(k) = at {
            let a = w.from.unwrap_or(a).min(b);
            p.vline(x(a as f32 + (b - a) as f32 * k), rect.y_range(), Stroke::new(1.5, pal().text));
        }
        if !w.done {
            p.text(rect.center(), Align2::CENTER_CENTER, "Reading\u{2026}", plain(13.5), pal().dim);
        }
        if hot.is_some() {
            r.on_hover_cursor(CursorIcon::ResizeHorizontal);
        }
        if let Some(from) = listen.map(|v| v.clamp(a, b.saturating_sub(SHORTEST))) {
            self.desk.wave.from = Some(from);
            if let Err(why) = self.state.try_sound(s, Some(from)) {
                self.say(ui, icons::INFO, why);
            }
        }
        ui.spacing_mut().item_spacing.x = 28.0;
        ui.columns(2, |cols| {
            cols.iter_mut().for_each(|c| c.spacing_mut().item_spacing.x = 8.0);
            for (ui, (label, v)) in cols.iter_mut().zip([("Fade in", &mut s.fade_in), ("Fade out", &mut s.fade_out)]) {
                let mut secs = *v as f32 / 1000.0;
                if slide(ui, label, &mut secs, 0.0..=FADE as f32 / 1000.0, color, |v| if v < 0.01 { "Off".into() } else { format!("{v:.2} s") }) {
                    *v = (secs * 1000.0).round() as u32;
                }
            }
        });
    }

    pub(super) fn remove_sound(&mut self, ui: &Ui, c: &mut Config, id: SoundId) {
        let Some((board, at)) = c.sounds.boards.iter().find_map(|b| Some((b.id, b.sounds.iter().position(|s| s.id == id)?))) else { return };
        let Some(s) = c.sounds.sound(id).cloned() else { return };
        let keys = c.hotkeys.iter().filter(|h| h.0 == Action::Play(id)).copied().collect();
        c.sounds.remove(id);
        c.tidy_keys();
        if self.page == Page::Sound(id) {
            self.page = Page::Soundboard;
        }
        self.gone(ui, s.name.clone(), Removed { at, keys, ..Removed::of(Gone::Sound(s, board)) });
    }

    pub(super) fn remove_board(&mut self, ui: &Ui, c: &mut Config, id: u32) {
        let Some(at) = c.sounds.boards.iter().position(|b| b.id == id) else { return };
        let b = c.sounds.boards[at].clone();
        let keys = c.hotkeys.iter().filter(|h| matches!(h.0, Action::Play(s) if b.sounds.iter().any(|o| o.id == s))).copied().collect();
        c.sounds.remove_board(id);
        c.tidy_keys();
        self.gone(ui, b.name.clone(), Removed { at, keys, ..Removed::of(Gone::Board(b)) });
    }
}

enum BoardDo {
    Rename,
    Remove,
    Move(usize),
}
