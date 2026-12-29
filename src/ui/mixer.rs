//! The mixer page: one console, with the channels scrolling sideways between
//! the edges and the mic and master staying put.
use super::*;

/// What is being dragged.
struct DraggedApp(String);
struct DraggedChannel(ChannelId);

const HEAD: f32 = 88.0;
const FOOT: f32 = 122.0;

/// Closed apps that still have to be put back.
fn waiting(c: &Config) -> String {
    let names: Vec<_> = c.moved.keys().map(|p| app_name(p.rsplit('\\').next().unwrap_or(p))).collect();
    if names.is_empty() {
        return String::new();
    }
    format!(" Still to go back to their old output: {}. Open them while SiR Audio is running and it does that by itself.", names.join(", "))
}

pub fn app_name(exe: &str) -> &str {
    match exe.len().checked_sub(4) {
        Some(n) if exe.is_char_boundary(n) && exe[n..].eq_ignore_ascii_case(".exe") => &exe[..n],
        _ => exe,
    }
}

fn page_of(t: Target) -> ChannelId {
    if let Target::Channel(id) | Target::Voice(id) = t { id } else { MIC }
}

fn mic_effects_on(m: &Mic) -> usize {
    let eq = m.eq.on && (m.eq.active().iter().any(|b| b.on && (b.gain != 0.0 || !b.kind.has_gain())) || (!m.eq.advanced && [m.eq.bass, m.eq.voice, m.eq.treble].iter().any(|v| *v != 0.0)));
    [eq, m.denoise.on, m.gate.on, m.compressor.on, m.smart.on, m.background.on, m.impact.on].iter().filter(|on| **on).count()
}

fn effects_on(s: &Strip) -> usize {
    let eq = s.eq.on && (s.eq.bands.iter().any(|b| b.on && (b.gain != 0.0 || !b.kind.has_gain())) || [s.eq.bass, s.eq.voice, s.eq.treble] != [0.0; 3]);
    [eq, s.spatial.on, s.smart.on, s.denoise.on, s.gate.on, s.compressor.on, s.boost_db > 0.0].iter().filter(|x| **x).count()
}

/// The channel that something of type `T` is being dragged for, if it was let
/// go over `rect`.
pub(super) fn dropped<T: Send + Sync + 'static>(ui: &Ui, rect: Rect) -> Option<Arc<T>> {
    let here = ui.rect_contains_pointer(rect) && ui.input(|i| i.pointer.any_released());
    if here && DragAndDrop::has_payload_of_type::<T>(ui.ctx()) { DragAndDrop::take_payload::<T>(ui.ctx()) } else { None }
}

pub(super) fn over<T: Send + Sync + 'static>(ui: &Ui, rect: Rect) -> bool {
    DragAndDrop::has_payload_of_type::<T>(ui.ctx()) && ui.rect_contains_pointer(rect)
}

pub(super) fn dragging<T: Send + Sync + 'static>(ui: &Ui) -> bool {
    DragAndDrop::has_payload_of_type::<T>(ui.ctx())
}

/// Marks a place where what is being dragged can go: a soft glow for every one,
/// and a strong one for the place it would go to now.
pub(super) fn place(ui: &Ui, rect: Rect, round: f32, color: Color32, here: bool) {
    let t = here as u8 as f32;
    let p = ui.painter();
    if here {
        p.rect_filled(rect, round, color.gamma_multiply(0.12));
    }
    let edge = 1.5 + 1.5 * t;
    for i in (1..=5).rev() {
        let i = i as f32;
        let r = rect.shrink(edge + i * 1.5);
        p.rect_stroke(r, (round - i * 1.5).max(0.0), Stroke::new(1.5, color.gamma_multiply((0.10 + 0.25 * t) * (1.0 - i / 6.0))), StrokeKind::Inside);
    }
    p.rect_stroke(rect.shrink(0.5), round, Stroke::new(edge, color.gamma_multiply(0.6 + 0.4 * t)), StrokeKind::Inside);
}

/// Dims a place where what is being dragged can't go.
fn no_place(ui: &Ui, rect: Rect, round: CornerRadius, back: Color32) {
    ui.painter().rect_filled(rect, round, back.gamma_multiply(0.6));
}

/// Follows the pointer while something is dragged.
pub(super) fn ghost(ui: &Ui, id: Id, glyph: &str, name: &str, color: Color32) {
    let Some(at) = ui.input(|i| i.pointer.interact_pos()) else { return };
    let p = ui.ctx().layer_painter(LayerId::new(Order::Tooltip, id));
    let g = p.layout_no_wrap(name.to_string(), strong(14.0), pal().text);
    let rect = Rect::from_min_size(at + vec2(10.0, 8.0), g.size() + vec2(48.0, 14.0));
    p.rect(rect, rd(8.0), pal().hover, Stroke::new(1.0, color), StrokeKind::Inside);
    icon(&p, pos2(rect.left() + 18.0, rect.center().y), glyph, 18.0, color);
    p.galley(rect.min + vec2(34.0, 7.0), g, pal().text);
}

/// Which of `n` places, each `width` wide, is at `x`.
fn landing_at(x: f32, width: f32, n: usize) -> usize {
    ((x / width).max(0.0) as usize).min(n.saturating_sub(1))
}

impl App {
    pub(super) fn mixer(&mut self, ui: &mut Ui, c: &mut Config, status: &Status) {
        ui.spacing_mut().item_spacing = vec2(gap(), gap());
        ui.horizontal(|ui| {
            ui.set_height(44.0);
            ui.label(RichText::new("Mixer").font(strong(24.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let w = ((ui.available_width() - gap()) / 2.0).clamp(150.0, 290.0);
                let d = &mut c.devices;
                device_pick(ui, w, Pick { glyph: icons::MIC, title: Some("Your mic"), none: "None" }, &mut d.mic, &status.inputs);
                device_pick(ui, w, Pick { glyph: icons::OUTPUT, title: Some("You listen on"), none: "Choose an output" }, &mut d.output, &status.outputs);
            });
        });
        self.banner(ui, c, status);

        let bottom = 92.0;
        let height = (ui.available_height() - bottom - gap()).max(360.0);
        let (console, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        self.console(ui, console, c, status);

        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), bottom), Sense::hover());
        let split = row.left() + (row.width() * 0.56).round();
        let left = Rect::from_min_max(row.min, pos2(split - gap() / 2.0, row.bottom()));
        let right = Rect::from_min_max(pos2(split + gap() / 2.0, row.top()), row.max);
        self.chatmix(ui, left, c);
        self.left_out(ui, right, c, status);
    }

    fn banner(&mut self, ui: &mut Ui, c: &mut Config, status: &Status) {
        let (glyph, color, text) = if let Some(e) = &status.error {
            (icons::WARN, pal().warn, e.clone())
        } else if !c.running {
            let own = c.own_devices(&status.driver);
            match c.device_problem(own) {
                Some(p) => (icons::WARN, pal().warn, p.to_string()),
                None => {
                    let n = |d: &Option<DeviceRef>| d.as_ref().map_or(String::new(), |d| d.name.clone());
                    let how = if own { "Every channel gets its own sound device in Windows".into() } else { format!("Your apps will play into {} behind the scenes, muted", n(&c.devices.spare)) };
                    (icons::INFO, pal().accent, format!("Ready to start. {how}, and you'll hear everything on {}.{}", n(&c.devices.output), waiting(c)))
                }
            }
        } else if status.other_mixer {
            (icons::WARN, pal().warn, "SteelSeries GG is running too. Two mixers will fight over your apps, so close GG while you use this one.".into())
        } else {
            return;
        };
        let mut open = false;
        Frame::new().fill(color.gamma_multiply(0.10)).stroke(Stroke::new(1.0, color.gamma_multiply(0.30))).corner_radius(rd(10.0)).inner_margin(Margin::symmetric(14, 8)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_width(ui.available_width());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    open = button(ui, icons::SETTINGS, "Devices", Look::Quiet).clicked();
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        widgets::glyph(ui, glyph, 20.0, color);
                        ui.add(Label::new(RichText::new(text).size(14.0)).wrap());
                    });
                });
            });
        });
        if open {
            self.page = Page::Settings(Tab::Devices);
        }
    }

    // ---- the console ----

    fn console(&mut self, ui: &mut Ui, rect: Rect, c: &mut Config, status: &Status) {
        let streamer = c.params.streamer_mode;
        let (least, most) = if streamer { (156.0, 320.0) } else { (124.0, 290.0) };
        // Channels first, then added mics.
        let ids: Vec<ChannelId> = c.params.channels.iter().map(|ch| ch.id).chain(c.params.voices.iter().map(|v| v.id)).collect();
        let n = ids.len();
        // Mic and master are as wide as the channels, within reason.
        let fixed = (rect.width() / (n as f32 + 2.8) * 2.0).clamp(292.0, if streamer { 460.0 } else { 420.0 }).round();
        let p = ui.painter();
        p.rect_filled(rect, rd(12.0), pal().panel);
        let split = rect.right() - fixed;
        let end = Rect::from_min_max(pos2(split, rect.top()), rect.max);
        p.rect_filled(end, CornerRadius { ne: rd(12.0) as u8, se: rd(12.0) as u8, ..Default::default() }, pal().fixed);

        let area = Rect::from_min_max(rect.min, pos2(split, rect.bottom()));
        // With few channels the last space stays about as wide as a channel.
        let width = ((area.width() - 104.0) / n.max(1) as f32).min(area.width() / (n as f32 + 0.8)).clamp(least, most).floor();
        let slot = (area.width() - width * n as f32).max(104.0);
        let mut inside = ui.new_child(UiBuilder::new().id_salt("console").max_rect(area).layout(Layout::left_to_right(Align::Min)));
        inside.set_clip_rect(area.shrink2(vec2(1.0, 0.0)));
        let out = ScrollArea::horizontal().id_salt("strips").auto_shrink(false).show(&mut inside, |ui| {
            let (all, _) = ui.allocate_exact_size(vec2(width * n as f32 + slot, area.height()), Sense::hover());
            let landing = self.drop_channel(ui, all, width, &ids, c);
            // Channels and mics stay apart.
            let channels = c.params.channels.len();
            let dragged = DragAndDrop::payload::<DraggedChannel>(ui.ctx()).and_then(|d| ids.iter().position(|i| *i == d.0));
            for (own, id) in ids.iter().enumerate() {
                let (i, target) = (own, target_of(&c.params, *id));
                // While one is dragged, the others already make room for it.
                let i = match landing {
                    Some((from, to)) if i == from => to,
                    Some((from, to)) if i > from && i <= to => i - 1,
                    Some((from, to)) if i < from && i >= to => i + 1,
                    _ => i,
                };
                let x = ui.ctx().animate_value_with_time(Id::unique(("strip place", *id)), i as f32, 0.12);
                let strip = Rect::from_min_size(all.min + vec2(x * width, 0.0), vec2(width, all.height()));
                // Off-screen strips cost nothing, unless they are being dragged.
                if ui.is_rect_visible(strip) || ui.ctx().is_being_dragged(Id::unique(("strip head", target))) {
                    self.strip(ui, strip, c, status, target);
                }
                let line = pos2(strip.right(), strip.top());
                ui.painter().vline(line.x, Rangef::new(line.y + 1.0, strip.bottom() - 1.0), Stroke::new(1.0, pal().line));
                if dragging::<DraggedChannel>(ui) {
                    let here = landing.is_some_and(|(from, _)| ids[from] == *id);
                    if dragged.is_some_and(|d| (d < channels) == (own < channels)) {
                        place(ui, strip.shrink2(vec2(3.0, 4.0)), rd(10.0), pal().accent, here);
                    } else {
                        no_place(ui, strip, CornerRadius::ZERO, pal().panel);
                    }
                }
            }
            let slot = Rect::from_min_max(pos2(all.left() + width * n as f32, all.top()), all.max);
            self.add_slot(ui, slot, c);
        });
        // A shadow where more channels are hidden.
        let hidden = out.content_size.x - area.width();
        for (there, x, dir) in [(out.state.clamped_offset().x > 1.0, area.left(), 1.0), (out.state.clamped_offset().x < hidden - 1.0, area.right(), -1.0)] {
            if there {
                let mut m = Mesh::default();
                let to = x + dir * 28.0;
                for (x, a) in [(x, pal().shadow), (to, 0)] {
                    m.colored_vertex(pos2(x, rect.top()), Color32::from_black_alpha(a));
                    m.colored_vertex(pos2(x, rect.bottom()), Color32::from_black_alpha(a));
                }
                m.add_triangle(0, 1, 2);
                m.add_triangle(1, 2, 3);
                ui.painter().add(m);
            }
        }

        let half = (fixed / 2.0).round();
        for (i, target) in [Target::Mic, Target::Master].into_iter().enumerate() {
            let strip = Rect::from_min_size(end.min + vec2(i as f32 * half, 0.0), vec2(half, end.height()));
            self.strip(ui, strip, c, status, target);
            if dragging::<DraggedApp>(ui) || dragging::<DraggedChannel>(ui) {
                let end = if i == 1 { rd(12.0) as u8 } else { 0 };
                no_place(ui, strip, CornerRadius { ne: end, se: end, ..Default::default() }, pal().fixed);
            }
            ui.painter().vline(strip.left(), Rangef::new(strip.top() + 1.0, strip.bottom() - 1.0), Stroke::new(1.0, if i == 0 { pal().edge } else { pal().line }));
        }
        ui.painter().rect_stroke(rect, rd(12.0), Stroke::new(1.0, pal().card_edge), StrokeKind::Inside);
    }

    /// Where a dragged channel comes from and where it would land. Puts it there
    /// when it is let go.
    fn drop_channel(&mut self, ui: &Ui, all: Rect, width: f32, ids: &[ChannelId], c: &mut Config) -> Option<(usize, usize)> {
        if !over::<DraggedChannel>(ui, all) {
            return None;
        }
        let at = ui.input(|i| i.pointer.interact_pos())?;
        let id = DragAndDrop::payload::<DraggedChannel>(ui.ctx())?.0;
        let from = ids.iter().position(|i| *i == id)?;
        let to = landing_at(at.x - all.left(), width, ids.len());
        let channels = c.params.channels.len();
        let to = if from < channels { to.min(channels - 1) } else { to.max(channels) };
        if dropped::<DraggedChannel>(ui, all).is_some() {
            if from < channels { c.params.move_channel(id, to) } else { c.params.move_voice(id, to - channels) }
        }
        Some((from, to))
    }

    /// The space after the last strip: for channels, and a smaller part for mics.
    fn add_slot(&mut self, ui: &mut Ui, rect: Rect, c: &mut Config) {
        let foot = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 124.0), rect.max);
        let rect = Rect::from_min_max(rect.min, pos2(rect.right(), foot.top() + 14.0));
        self.add_mic_slot(ui, foot);
        let r = ui.interact(rect.shrink(12.0), ui.scope_id().with("add channel"), Sense::click());
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Add a channel"));
        let hot = over::<DraggedApp>(ui, rect);
        let t = ui.ctx().animate_bool_responsive(r.id, r.hovered() || r.has_focus() || hot);
        let p = ui.painter();
        p.rect_filled(r.rect, rd(10.0), pal().raised.gamma_multiply(0.7 * t));
        let edge = Stroke::new(1.0, pal().edge.lerp_to_gamma(pal().accent, if hot { 1.0 } else { t * 0.6 }));
        let b = r.rect.shrink(0.5);
        let round = [b.left_top(), b.right_top(), b.right_bottom(), b.left_bottom(), b.left_top()];
        p.extend(Shape::dashed_line(&round, edge, 6.0, 5.0));
        if dragging::<DraggedApp>(ui) {
            place(ui, r.rect, rd(10.0), pal().accent, hot);
        }
        let p = ui.painter();
        let mid = r.rect.center();
        p.circle_filled(mid - vec2(0.0, 22.0), 20.0, pal().raised.lerp_to_gamma(pal().accent, t));
        icon(p, mid - vec2(0.0, 22.0), icons::ADD, 20.0, pal().text.lerp_to_gamma(ink_on(pal().accent), t));
        p.text(mid + vec2(0.0, 14.0), Align2::CENTER_CENTER, if rect.width() < 150.0 { "Add" } else { "Add a channel" }, strong(14.0), pal().text);
        if rect.width() >= 190.0 {
            p.text(mid + vec2(0.0, 36.0), Align2::CENTER_CENTER, "or drop an app here", plain(13.0), pal().faint);
        }
        if let Some(app) = dropped::<DraggedApp>(ui, rect) {
            if let Some(id) = self.add_channel(ui, c) {
                let name = app_name(&app.0);
                let mut name: String = name.chars().take(32).collect();
                if let Some(first) = name.get_mut(..1) {
                    first.make_ascii_uppercase();
                }
                if let Some(ch) = c.params.channel_mut(id) {
                    ch.name = name;
                    ch.icon = "app".into();
                }
                c.rules.insert(app.0.to_lowercase(), Some(id));
            }
        } else if r.clicked() {
            self.new_channel(ui, c);
        }
        r.on_hover_text("A channel has its own volume, effects and shortcuts.");
    }

    fn add_mic_slot(&mut self, ui: &mut Ui, rect: Rect) {
        let r = ui.interact(rect.shrink(12.0), ui.scope_id().with("add mic"), Sense::click());
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Add a mic"));
        let t = ui.ctx().animate_bool_responsive(r.id, r.hovered() || r.has_focus());
        let p = ui.painter();
        p.rect_filled(r.rect, rd(10.0), pal().raised.gamma_multiply(0.7 * t));
        let b = r.rect.shrink(0.5);
        p.extend(Shape::dashed_line(&[b.left_top(), b.right_top(), b.right_bottom(), b.left_bottom(), b.left_top()], Stroke::new(1.0, pal().edge.lerp_to_gamma(pal().accent, t * 0.6)), 6.0, 5.0));
        let mid = r.rect.center();
        p.circle_filled(mid - vec2(0.0, 14.0), 16.0, pal().raised.lerp_to_gamma(pal().accent, t));
        icon(p, mid - vec2(0.0, 14.0), icons::MIC, 17.0, pal().text.lerp_to_gamma(ink_on(pal().accent), t));
        p.text(mid + vec2(0.0, 18.0), Align2::CENTER_CENTER, if rect.width() < 118.0 { "Add mic" } else { "Add a mic" }, strong(14.0), pal().text);
        if r.clicked() {
            self.page = Page::NewMic;
        }
        r.on_hover_text("Another microphone in Windows, for a voice changer for example. It has its own sound, volume and effects.");
    }

    fn strip(&mut self, ui: &mut Ui, rect: Rect, c: &mut Config, status: &Status, target: Target) {
        let id = Id::unique(("strip", target));
        let mut child = ui.new_child(UiBuilder::new().id_salt(id).max_rect(rect));
        let ui = &mut child;
        let (glyph, color) = look(target, &c.params);
        let name = target.name(&c.params);
        let streamer = c.params.streamer_mode;
        let channel = if let Target::Channel(id) = target { Some(id) } else { None };

        // Apps can be dropped anywhere on the strip.
        if let Some(ch) = channel {
            if dragging::<DraggedApp>(ui) {
                place(ui, rect.shrink2(vec2(3.0, 4.0)), rd(10.0), pal().accent, over::<DraggedApp>(ui, rect));
            }
            if let Some(d) = dropped::<DraggedApp>(ui, rect) {
                c.rules.insert(d.0.to_lowercase(), Some(ch));
            }
        }

        self.strip_head(ui, rect, c, target, glyph, &name, color);

        let foot = Rect::from_min_max(pos2(rect.left(), rect.bottom() - FOOT), rect.max);
        let keys = Rect::from_min_max(pos2(rect.left() + 12.0, foot.top() - 46.0), pos2(rect.right() - 12.0, foot.top() - 12.0));
        let zone = Rect::from_min_max(pos2(rect.left() + 8.0, rect.top() + HEAD), pos2(rect.right() - 8.0, keys.top() - 6.0));
        let meter = self.meter(target, &c.params);
        let stream_meter = if target == Target::Master { self.meters[STREAM_METER] } else { meter };
        let effects = match target {
            Target::Channel(id) => c.params.channel(id).map(|ch| effects_on(&ch.strip)),
            Target::Mic => Some(1),
            Target::Voice(id) => c.params.voice(id).map(|v| mic_effects_on(&v.mic)),
            Target::Master => None,
        };
        let p = &mut c.params;
        let pair = match target {
            Target::Master => Some((&mut p.master, &mut p.stream_master)),
            Target::Mic => Some((&mut p.mic.out, &mut p.mic.stream)),
            Target::Voice(id) => p.voice_mut(id).map(|v| (&mut v.mic.out, &mut v.mic.stream)),
            Target::Channel(id) => p.channel_mut(id).map(|ch| (&mut ch.strip.monitor, &mut ch.strip.stream)),
        };
        let Some((mine, stream)) = pair else { return };
        let is_mic = matches!(target, Target::Mic | Target::Voice(_));
        let mine_is = if is_mic { ("Apps", icons::CHAT_APPS) } else { ("You", icons::OUTPUT) };
        let mut faders = vec![(mine, mine_is, meter)];
        if streamer {
            faders.push((stream, ("Stream", icons::STREAM), stream_meter));
        }
        let n = faders.len();
        let wide = zone.width() / n as f32;
        let count = n + effects.is_some() as usize;
        let key_w = (keys.width() - 6.0 * (count - 1) as f32) / count as f32;
        for (i, (f, (who, who_glyph), meter)) in faders.into_iter().enumerate() {
            let mut lane = Rect::from_min_size(zone.min + vec2(i as f32 * wide, 0.0), vec2(wide, zone.height()));
            let p = ui.painter();
            if streamer {
                icon(p, pos2(lane.center().x - 20.0, lane.top() + 7.0), who_glyph, 14.0, pal().faint);
                p.text(pos2(lane.center().x - 9.0, lane.top() + 7.0), Align2::LEFT_CENTER, who, plain(12.0), pal().dim);
                lane.min.y += 14.0;
            }
            let value = Rect::from_min_max(pos2(lane.left(), lane.bottom() - 22.0), lane.max);
            let mid = lane.center().x + if n == 1 { 6.0 } else { 0.0 };
            p.text(pos2(mid, value.center().y), Align2::CENTER_CENTER, percent(f.level), strong(15.0), if f.mute { pal().faint } else { pal().text });
            lane.max.y = value.top();
            fader(ui, lane, id.with(("fader", i)), f, meter, color, n == 1, &format!("{name} volume, {who}"));

            let key = Rect::from_min_size(keys.min + vec2(i as f32 * (key_w + 6.0), 0.0), vec2(key_w, 34.0));
            let (off, on) = if is_mic { (icons::MIC, icons::MIC_MUTED) } else { (icons::SOUND, icons::MUTED) };
            let what = if streamer { format!("{name} for {}", who.to_lowercase()) } else { name.clone() };
            let tip = if f.mute { format!("Unmute {what}") } else { format!("Mute {what}") };
            if console_key(ui, key, id.with(("mute", i)), if f.mute { on } else { off }, f.mute.then_some(pal().mute), &tip).clicked() {
                f.mute = !f.mute;
            }
        }
        if let Some(on) = effects {
            let key = Rect::from_min_size(keys.min + vec2(n as f32 * (key_w + 6.0), 0.0), vec2(key_w, 34.0));
            let tip = match (target, on) {
                (Target::Mic, _) => "Equalizer and effects".to_string(),
                (_, 0) => "Equalizer and effects: none on".into(),
                (_, n) => format!("Equalizer and effects: {n} on"),
            };
            if console_key(ui, key, id.with("effects"), icons::EFFECTS, None, &tip).clicked() {
                self.page = Page::Channel(page_of(target));
            }
            if on > 0 {
                ui.painter().circle_filled(key.right_top() + vec2(-8.0, 8.0), 3.0, color);
            }
        }

        ui.painter().hline(rect.x_range().shrink(12.0), foot.top(), Stroke::new(1.0, pal().line));
        let inside = foot.shrink2(vec2(8.0, 6.0));
        let mut ui = ui.new_child(UiBuilder::new().id_salt("foot").max_rect(inside).layout(Layout::top_down(Align::Min)));
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.shrink_clip_rect(inside.expand2(vec2(4.0, 2.0)));
        match target {
            Target::Channel(id) => self.app_list(&mut ui, status, Some(id), color),
            Target::Mic => self.mic_list(&mut ui, status, None, "SiR Mic", color),
            Target::Voice(id) => self.mic_list(&mut ui, status, Some(id), &format!("SiR {name}"), color),
            Target::Master => {
                ui.add_space(2.0);
                ui.spacing_mut().item_spacing.x = 8.0;
                switch_row(&mut ui, &mut c.params.streamer_mode, pal().accent, "Stream mix");
                let w = ui.available_width();
                if c.params.streamer_mode {
                    ui.label(RichText::new("Send it to").size(12.0).color(pal().dim));
                    device_pick(&mut ui, w, Pick { glyph: icons::STREAM, title: None, none: "Not sent" }, &mut c.devices.stream_out, &status.outputs);
                } else {
                    ui.add(Label::new(RichText::new("Gives your stream its own volume for every channel.").size(12.0).color(pal().faint)).wrap());
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn strip_head(&mut self, ui: &mut Ui, rect: Rect, c: &mut Config, target: Target, glyph: &str, name: &str, color: Color32) {
        let head = Rect::from_min_size(rect.min, vec2(rect.width(), HEAD));
        let movable = matches!(target, Target::Channel(_) | Target::Voice(_));
        let sense = if movable { Sense::click_and_drag() } else { Sense::click() };
        let key = Id::unique(("strip head", target));
        let r = ui.interact(head, key, sense);
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Open {name}")));
        let p = ui.painter();
        let t = ui.ctx().animate_bool_responsive(r.id, r.hovered() && target != Target::Master);
        p.rect_filled(Rect::from_center_size(pos2(rect.center().x, rect.top() + 1.5), vec2(rect.width() - 24.0, 3.0)), 1.5, color.gamma_multiply(0.85));
        badge(p, pos2(rect.center().x, head.top() + 32.0), 38.0 + 2.0 * t, glyph, color);
        // One line if it fits, else two smaller ones.
        let row = Rect::from_min_max(pos2(rect.left() + 8.0, head.top() + 54.0), pos2(rect.right() - 8.0, head.bottom() - 2.0));
        let mut g = p.layout_no_wrap(name.into(), strong(15.0), pal().text);
        if g.size().x > row.width() {
            let mut job = text::LayoutJob::simple(name.into(), strong(13.0), pal().text, row.width());
            job.wrap.max_rows = 2;
            job.halign = Align::Center;
            g = p.layout_job(job);
            p.galley(pos2(row.center().x, row.center().y - g.size().y / 2.0), g.clone(), pal().text);
        } else {
            p.galley(row.center() - g.size() / 2.0, g.clone(), pal().text);
        }
        let cut = g.elided;
        if r.has_focus() {
            p.rect_stroke(head.shrink(4.0), rd(8.0), Stroke::new(1.5, pal().accent), StrokeKind::Inside);
        }
        if target != Target::Master && r.clicked() {
            self.page = Page::Channel(page_of(target));
        }
        let (Target::Channel(id) | Target::Voice(id)) = target else {
            if target == Target::Mic {
                r.on_hover_text("Open mic settings");
            }
            let pen = Rect::from_min_size(pos2(rect.right() - 34.0, rect.top() + 8.0), Vec2::splat(28.0));
            let m = ui.interact(pen, key.with("face"), Sense::click());
            let m = icon_button_at(ui, pen, m, icons::EDIT, "Change icon and colour");
            let marks = if target == Target::Mic { &mut c.params.mic_mark } else { &mut c.params.master_mark };
            Popup::menu(&m).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| super::channel::face_menu(ui, marks, glyph, color, true));
            return;
        };
        r.dnd_set_drag_payload(DraggedChannel(id));
        if r.dragged() {
            ghost(ui, r.id.with("ghost"), glyph, name, color);
            // Reach channels that are off to one side.
            if let Some(at) = ui.input(|i| i.pointer.interact_pos()) {
                let clip = ui.clip_rect();
                let push = if at.x > clip.right() - 40.0 { -8.0 } else if at.x < clip.left() + 40.0 { 8.0 } else { 0.0 };
                if push != 0.0 {
                    ui.scroll_with_delta(vec2(push, 0.0));
                }
            }
        }
        let tip = if cut { format!("{name}. Click to open, drag to move.") } else { "Click to open, drag to move.".into() };
        let r = r.on_hover_text(tip);
        let more = Rect::from_min_size(pos2(rect.right() - 34.0, rect.top() + 8.0), Vec2::splat(28.0));
        let m = ui.interact(more, key.with("more"), Sense::click());
        let m = icon_button_at(ui, more, m, icons::MORE, "More");
        Popup::menu(&m).show(|ui| self.channel_menu(ui, c, id));
        Popup::context_menu(&r).show(|ui| self.channel_menu(ui, c, id));
    }

    /// Everything that can be done to a channel as a whole.
    pub(super) fn channel_menu(&mut self, ui: &mut Ui, c: &mut Config, id: ChannelId) {
        if c.params.voice(id).is_some() {
            return self.voice_menu(ui, c, id);
        }
        menu_fit(ui, 200.0, []);
        let n = c.params.channels.len();
        let Some(at) = c.params.channels.iter().position(|ch| ch.id == id) else { return };
        if menu_row(ui, icons::EDIT, "Name, icon and colour", false).clicked() {
            self.page = Page::Channel(id);
            self.naming = true;
        }
        if menu_row(ui, icons::COPY, "Duplicate", false).clicked() {
            c.params.duplicate(id);
        }
        ui.add_enabled_ui(at > 0, |ui| {
            if menu_row(ui, icons::LEFT, "Move left", false).clicked() {
                c.params.move_channel(id, at - 1);
            }
        });
        ui.add_enabled_ui(at + 1 < n, |ui| {
            if menu_row(ui, icons::RIGHT, "Move right", false).clicked() {
                c.params.move_channel(id, at + 1);
            }
        });
        if menu_row(ui, icons::REMOVE, "Remove", false).clicked() {
            self.remove_channel(ui, c, id);
        }
    }

    // ---- apps ----

    /// Icon and name of an app in a list.
    fn app_face(&mut self, ui: &Ui, status: &Status, exe: &str, rect: Rect, ink: Color32) {
        self.app_icon(ui, status, exe, Rect::from_center_size(pos2(rect.left() + 15.0, rect.center().y), Vec2::splat(18.0)));
        let room = Rect::from_min_max(pos2(rect.left() + 30.0, rect.top()), pos2(rect.right() - 16.0, rect.bottom()));
        line(ui.painter(), room, Align::Min, app_name(exe), plain(13.5), ink);
    }

    fn app_row(&mut self, ui: &mut Ui, status: &Status, app: &AppInfo, color: Color32, width: f32) {
        let name = app_name(&app.exe);
        let id = Id::unique(("app", &app.exe));
        let (rect, _) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
        let r = ui.interact(rect, id, Sense::click_and_drag());
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
        if r.hovered() || r.has_focus() {
            ui.painter().rect_filled(rect, rd(6.0), pal().hover);
        }
        let ink = if app.stuck { pal().warn } else if app.playing { pal().text } else { pal().dim };
        self.app_face(ui, status, &app.exe, rect, ink);
        let at = pos2(rect.right() - 9.0, rect.center().y);
        if app.stuck {
            icon(ui.painter(), at, icons::WARN, 14.0, pal().warn);
        } else if app.playing {
            ui.painter().circle_filled(at, 3.0, color);
        }
        r.dnd_set_drag_payload(DraggedApp(app.exe.clone()));
        if r.dragged() {
            ghost(ui, id.with("ghost"), icons::APP, name, color);
        }
        let state = if app.playing { "playing" } else { "quiet" };
        let tip = if app.stuck {
            format!("{name} is still playing on its old output. Restart it. If that doesn't help, set its output to Default in its own settings.")
        } else {
            format!("{name}, {state}. Drag it to another channel.")
        };
        r.on_hover_text(tip).on_hover_cursor(CursorIcon::Grab);
    }

    fn app_list(&mut self, ui: &mut Ui, status: &Status, channel: Option<ChannelId>, color: Color32) {
        let apps: Vec<_> = status.apps.iter().filter(|a| a.channel == channel).cloned().collect();
        if apps.is_empty() {
            let rect = ui.max_rect();
            icon(ui.painter(), rect.center() - vec2(0.0, 12.0), icons::DROP, 22.0, pal().edge);
            ui.painter().text(rect.center() + vec2(0.0, 12.0), Align2::CENTER_CENTER, "Drop apps here", plain(13.0), pal().faint);
            return;
        }
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let w = ui.available_width();
            apps.iter().for_each(|a| self.app_row(ui, status, a, color, w));
        });
    }

    /// Who is using the mic, or an added one, and what is wrong with it.
    pub(super) fn mic_list(&mut self, ui: &mut Ui, status: &Status, voice: Option<ChannelId>, device: &str, color: Color32) {
        if let Some(exe) = voice.and_then(|v| status.loops.get(&v)) {
            ui.horizontal(|ui| {
                glyph(ui, icons::WARN, 15.0, pal().warn);
                ui.add(Label::new(RichText::new(format!("{} would hear itself", app_name(exe))).size(12.5).color(pal().warn)).truncate());
            }).response.on_hover_text(super::voices::loop_text(exe, device));
        }
        let apps: Vec<MicApp> = status.mic_apps.iter().filter(|a| a.voice == voice).cloned().collect();
        if apps.is_empty() {
            let rect = ui.max_rect();
            icon(ui.painter(), rect.center() - vec2(0.0, 12.0), icons::MIC, 22.0, pal().edge);
            ui.painter().text(rect.center() + vec2(0.0, 12.0), Align2::CENTER_CENTER, "No app is using it", plain(13.0), pal().faint);
            return;
        }
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for app in &apps {
                let name = app_name(&app.exe);
                let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
                r.widget_info(|| WidgetInfo::labeled(Role::Label, true, name));
                if r.hovered() {
                    ui.painter().rect_filled(rect, rd(6.0), pal().hover);
                }
                let ink = if app.direct { pal().warn } else if app.active { pal().text } else { pal().dim };
                self.app_face(ui, status, &app.exe, rect, ink);
                let at = pos2(rect.right() - 9.0, rect.center().y);
                if app.direct {
                    icon(ui.painter(), at, icons::WARN, 14.0, pal().warn);
                } else if app.active {
                    ui.painter().circle_filled(at, 3.0, color);
                }
                let now = if app.active { "is recording" } else { "has the mic open but isn't recording" };
                r.on_hover_text(if app.direct {
                    format!("{name} {now}, straight from your mic, without noise cancellation or effects. Choose SiR Mic as the microphone in its own settings.")
                } else {
                    format!("{name} {now} through {device}.")
                });
            }
        });
    }

    fn left_out(&mut self, ui: &mut Ui, rect: Rect, c: &mut Config, status: &Status) {
        ui.painter().rect(rect, rd(10.0), pal().panel, Stroke::new(1.0, pal().card_edge), StrokeKind::Inside);
        if dragging::<DraggedApp>(ui) {
            place(ui, rect, rd(10.0), pal().accent, over::<DraggedApp>(ui, rect));
        }
        if let Some(d) = dropped::<DraggedApp>(ui, rect) {
            c.rules.insert(d.0.to_lowercase(), None);
        }
        let mut ui = ui.new_child(UiBuilder::new().id_salt("left out").max_rect(rect.shrink2(vec2(16.0, 12.0))).layout(Layout::top_down(Align::Min)));
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            glyph(ui, icons::LEFT_OUT, 18.0, pal().dim);
            ui.label(RichText::new("Not in the mixer").font(strong(15.0)));
        });
        let apps: Vec<_> = status.apps.iter().filter(|a| a.channel.is_none()).cloned().collect();
        if apps.is_empty() {
            caption(&mut ui, "Drop an app here and it plays straight to Windows, as if SiR Audio weren't there.");
            return;
        }
        ScrollArea::horizontal().auto_shrink(false).show(&mut ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for a in &apps {
                    let g = ui.painter().layout_no_wrap(app_name(&a.exe).into(), plain(13.5), pal().text);
                    self.app_row(ui, status, a, pal().dim, (g.size().x + 52.0).min(190.0));
                }
            });
        });
    }

    // ---- ChatMix ----

    fn chatmix(&mut self, ui: &mut Ui, rect: Rect, c: &mut Config) {
        ui.painter().rect(rect, rd(10.0), pal().panel, Stroke::new(1.0, pal().card_edge), StrokeKind::Inside);
        let inside = rect.shrink2(vec2(16.0, 12.0));
        let top = Rect::from_min_size(inside.min, vec2(inside.width(), 22.0));
        icon(ui.painter(), pos2(top.left() + 9.0, top.center().y), icons::CHATMIX, 18.0, pal().dim);
        ui.painter().text(pos2(top.left() + 26.0, top.center().y), Align2::LEFT_CENTER, "ChatMix", strong(15.0), pal().text);
        let v = c.params.chatmix;
        let says = match (v.abs() * 100.0).round() as i32 {
            0 => "Balanced".to_string(),
            n => format!("{n}% {}", if v < 0.0 { "left" } else { "right" }),
        };
        ui.painter().text(top.right_center(), Align2::RIGHT_CENTER, says, plain(13.0), pal().dim);

        let row = Rect::from_min_max(pos2(inside.left(), top.bottom() + 10.0), inside.max);
        let chip = (row.width() * 0.29).clamp(96.0, 170.0);
        let left = Rect::from_min_size(row.min, vec2(chip, row.height()));
        let right = Rect::from_min_size(pos2(row.right() - chip, row.top()), vec2(chip, row.height()));
        self.mix_side(ui, left, c, Side::Left);
        self.mix_side(ui, right, c, Side::Right);

        let area = Rect::from_min_max(pos2(left.right() + 12.0, row.top()), pos2(right.left() - 12.0, row.bottom()));
        let mut r = ui.interact(area, ui.scope_id().with("chatmix"), Sense::click_and_drag());
        let track = Rect::from_center_size(area.center(), vec2(area.width() - 20.0, 6.0));
        let v = &mut c.params.chatmix;
        if let Some(p) = r.interact_pointer_pos().filter(|_| r.dragged() || r.is_pointer_button_down_on()) {
            let t = ((p.x - track.left()) / track.width() * 2.0 - 1.0).clamp(-1.0, 1.0);
            *v = if t.abs() < 0.04 { 0.0 } else { (t * 50.0).round() / 50.0 };
            r.mark_changed();
        }
        if r.double_clicked() {
            *v = 0.0;
        }
        if r.has_focus() {
            ui.memory_mut(|m| m.set_focus_lock_filter(r.id, EventFilter { horizontal_arrows: true, ..Default::default() }));
            let d = ui.input(|i| i.num_presses(Key::ArrowRight) as i32 - i.num_presses(Key::ArrowLeft) as i32);
            if d != 0 {
                *v = ((*v + d as f32 * 0.1) * 10.0).round() / 10.0;
                *v = v.clamp(-1.0, 1.0);
            }
        }
        let now = *v as f64;
        r.widget_info(|| WidgetInfo::slider(true, now, "ChatMix"));
        let v = *v;
        let side = |s: Side| c.params.channels.iter().find(|ch| ch.side == s).map_or(pal().faint, |ch| rgb(ch.color));
        let (a, b) = (side(Side::Left), side(Side::Right));
        let p = ui.painter();
        p.rect_filled(track, 3.0, pal().track);
        let mid = track.center().x;
        let half = track.width() / 2.0;
        let ga = chatmix_gain(v, Side::Left).sqrt();
        let gb = chatmix_gain(v, Side::Right).sqrt();
        p.rect_filled(Rect::from_x_y_ranges(Rangef::new(mid - half * ga, mid), track.y_range()), 3.0, a.gamma_multiply(0.85));
        p.rect_filled(Rect::from_x_y_ranges(Rangef::new(mid, mid + half * gb), track.y_range()), 3.0, b.gamma_multiply(0.85));
        p.vline(mid, Rangef::new(track.top() - 6.0, track.bottom() + 6.0), Stroke::new(1.0, pal().edge));
        let held = ui.ctx().animate_bool_responsive(r.id.with("held"), r.hovered() || r.dragged());
        let at = pos2(mid + v * half, track.center().y);
        p.circle_filled(at, 9.0 + 4.0 * held, pal().text.gamma_multiply(0.08));
        p.circle(at, 9.0, pal().cap, Stroke::new(1.5, if r.has_focus() { pal().accent } else { pal().text }));
        r.on_hover_text("Slide towards the side you want to hear more of. Double-click to centre.");
    }

    /// The channels at one end of ChatMix. Click to choose others.
    fn mix_side(&mut self, ui: &mut Ui, rect: Rect, c: &mut Config, side: Side) {
        let r = ui.interact(rect, ui.scope_id().with(("side", side as u8)), Sense::click());
        let names: Vec<_> = c.params.channels.iter().filter(|ch| ch.side == side).map(|ch| ch.name.clone()).collect();
        let text = match names.as_slice() {
            [] => "Choose".to_string(),
            [one] => one.clone(),
            [one, rest @ ..] => format!("{one} +{}", rest.len()),
        };
        let where_ = if side == Side::Left { "left" } else { "right" };
        r.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, format!("ChatMix, {where_}: {text}")));
        let p = ui.painter();
        p.rect_filled(rect, rd(8.0), surface(ui, &r, pal().raised));
        let first = c.params.channels.iter().find(|ch| ch.side == side);
        let (glyph, color) = first.map_or((icons::ADD, pal().faint), |ch| look(Target::Channel(ch.id), &c.params));
        icon(p, pos2(rect.left() + 18.0, rect.center().y), glyph, 18.0, color);
        icon(p, pos2(rect.right() - 13.0, rect.center().y), icons::DOWN, 12.0, pal().dim);
        let room = Rect::from_min_max(pos2(rect.left() + 34.0, rect.top()), pos2(rect.right() - 24.0, rect.bottom()));
        line(p, room, Align::Min, &text, plain(14.0), if names.is_empty() { pal().faint } else { pal().text });
        ring(ui, &r, 8.0);
        let tip = if names.is_empty() { "Choose the channels for this end.".to_string() } else { format!("{}. Click to change.", names.join(", ")) };
        let r = r.on_hover_text(tip);
        Popup::menu(&r).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            menu_fit(ui, 210.0, c.params.channels.iter().map(|ch| ch.name.as_str()));
            menu_heading(ui, &format!("Channels on the {where_}"));
            ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for ch in &mut c.params.channels {
                    let on = ch.side == side;
                    if menu_row(ui, icons::channel(&ch.icon), &ch.name, on).clicked() {
                        ch.side = if on { Side::None } else { side };
                    }
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dragged_channel_lands_under_the_pointer() {
        let at = |x| landing_at(x, 200.0, 4);
        assert_eq!([at(-30.0), at(0.0), at(199.0), at(201.0), at(790.0), at(5000.0)], [0, 0, 0, 1, 3, 3]);
        assert_eq!(landing_at(10.0, 200.0, 0), 0);
    }

    #[test]
    fn app_names_lose_only_the_extension() {
        assert_eq!(app_name("Discord.exe"), "Discord");
        assert_eq!(app_name("THING.EXE"), "THING");
        assert_eq!(app_name("exe"), "exe");
        assert_eq!(app_name("ゲーム"), "ゲーム");
    }
}
