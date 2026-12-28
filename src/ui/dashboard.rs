//! Settings > Dashboard: everything about remote controls that belongs on the PC.
use super::*;
use crate::remote::{ago, Access, Offer, Report, CODE_LIFE, MAX_DEVICES};
use qrcodegen::{QrCode, QrCodeEcc};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

impl App {
    pub(super) fn dashboard(&mut self, ui: &mut Ui, c: &mut Config) {
        let state = self.state.clone();
        let remote = &state.remote;
        let report = remote.report();
        let shade = if c.dashboard.on { pal().accent } else { pal().dim };
        card(ui, |ui| {
            heading(ui, icons::PHONE, "Phone and tablet dashboard", "A remote control for the mixer, in the browser of a phone or tablet in your home network. Nothing to install.", shade, |ui| {
                switch(ui, &mut c.dashboard.on, pal().accent, "Phone and tablet dashboard");
            });
            if c.dashboard.on {
                self.address(ui, c, &report);
            }
        });
        if c.dashboard.on {
            if let Report::Open(at) = &report {
                card(ui, |ui| match (remote.offered(), at.first()) {
                    (Some(offer), Some(at)) => {
                        ui.ctx().request_repaint_after_secs(0.5);
                        self.pairing(ui, &offer, &at.to_string());
                    }
                    _ => {
                        let full = remote.devices().len() >= MAX_DEVICES;
                        heading(ui, icons::ADD, "Pair a phone or tablet", "Shows a code that works once, for three minutes.", pal().accent, |ui| {
                            ui.add_enabled_ui(!full, |ui| {
                                if button(ui, icons::PHONE, "Pair a device", Look::Plain).clicked() {
                                    remote.offer();
                                }
                            });
                        });
                    }
                });
            }
        }
        let devices = remote.devices();
        if !devices.is_empty() {
            card(ui, |ui| {
                heading(ui, icons::DEVICES, "Paired devices", "Each has its own pages and look. View only: it shows the mixer but can't change it.", pal().accent, |_| {});
                for (d, online) in devices {
                    ui.push_id(d.id.clone(), |ui| self.paired(ui, d, online));
                }
            });
        }
        card(ui, |ui| {
            heading(ui, icons::INFO, "Good to know", "", pal().accent, |_| {});
            caption(ui, "Only devices you paired can see or change anything, and only the mixer: no files, programs or other settings.");
            caption(ui, "What they send isn't encrypted, as is usual inside a home network. Someone who can already listen in on your network could read it, so leave this off in networks you share with strangers.");
            caption(ui, "It never goes over the internet. A VPN on the PC or the phone may need its option for local network sharing turned on.");
        });
    }

    fn address(&mut self, ui: &mut Ui, c: &mut Config, report: &Report) {
        let say = |ui: &mut Ui, glyph: &str, color: Color32, text: &str| {
            ui.horizontal(|ui| {
                widgets::glyph(ui, glyph, 16.0, color);
                ui.add(Label::new(RichText::new(text).size(13.5).color(pal().text)).wrap());
            });
        };
        match report {
            Report::Open(all) => {
                for at in all {
                    ui.horizontal(|ui| {
                        widgets::glyph(ui, icons::CHECK, 16.0, pal().live);
                        let url = format!("http://{at}");
                        ui.add(Label::new(RichText::new(&url).font(strong(17.0))).selectable(true));
                        if icon_button(ui, icons::COPY, "Copy the address", 30.0).clicked() {
                            ui.ctx().copy_text(url);
                        }
                    });
                }
            }
            Report::Waiting(Access::Public) => {
                say(ui, icons::WARN, pal().warn, "Windows treats your network as a public one, like in a café, so the dashboard stays closed. If this is your home network, open its page in Windows, choose Private network, and come back.");
                #[cfg(windows)]
                if button(ui, icons::SETTINGS, "Open Windows' network settings", Look::Plain).clicked() {
                    crate::win::network::open_network_settings();
                }
            }
            Report::Waiting(Access::Firewall) => {
                static ASKING: AtomicBool = AtomicBool::new(false);
                say(ui, icons::WARN, pal().warn, "One step left: Windows Firewall has to let your phone reach SiR Audio. Windows will ask you to confirm. It only opens this app, only in private networks, and only to devices in the same network.");
                ui.add_enabled_ui(!ASKING.load(Relaxed), |ui| {
                    if button(ui, icons::CHECK, "Allow in Windows Firewall", Look::Plain).clicked() && !ASKING.swap(true, Relaxed) {
                        let state = self.state.clone();
                        std::thread::spawn(move || {
                            #[cfg(windows)]
                            crate::win::network::ask_for_rule();
                            state.remote.recheck.store(true, Relaxed);
                            ASKING.store(false, Relaxed);
                        });
                    }
                });
            }
            Report::Waiting(_) => say(ui, icons::WARN, pal().warn, "This PC isn't in a home network right now. The dashboard opens by itself once it is."),
            Report::Failed(why) => say(ui, icons::WARN, pal().warn, why),
            Report::Off | Report::Starting => say(ui, icons::INFO, pal().dim, "Starting…"),
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new("Port").size(13.5).color(pal().dim));
            let port = DragValue::new(&mut c.dashboard.port).range(1024..=65535).speed(0.0).update_while_editing(false);
            ui.add(port).on_hover_text("Only change this if another program uses it.");
            ui.label(RichText::new("Click to change. Paired devices then need the new address.").size(13.0).color(pal().faint));
        });
    }

    fn pairing(&mut self, ui: &mut Ui, offer: &Offer, at: &str) {
        ui.horizontal(|ui| {
            qr(ui, &format!("http://{at}/#k={}", offer.secret), 205.0);
            ui.add_space(14.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.label(RichText::new("Point the phone's camera at the square").font(strong(16.0)));
                caption(ui, &format!("Or open http://{at} on it and type this code:"));
                let code = format!("{} {}", &offer.code[..3], &offer.code[3..]);
                ui.label(RichText::new(code).font(strong(38.0)).color(pal().accent));
                let left = offer.left.as_secs() + 1;
                let part = offer.left.as_secs_f32() / CODE_LIFE.as_secs_f32();
                let (bar, _) = ui.allocate_exact_size(vec2(240.0, 4.0), Sense::hover());
                ui.painter().rect_filled(bar, 2.0, pal().track);
                ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(240.0 * part, 4.0)), 2.0, pal().accent);
                caption(ui, &format!("Works once, for another {}:{:02}.", left / 60, left % 60));
                if button(ui, icons::CLOSE, "Cancel", Look::Plain).clicked() {
                    self.state.remote.take_back_offer();
                }
            });
        });
    }

    fn paired(&mut self, ui: &mut Ui, d: crate::remote::Device, online: bool) {
        let state = self.state.clone();
        ui.horizontal(|ui| {
            ui.set_min_height(38.0);
            glyph(ui, icons::PHONE, 20.0, if online { pal().live } else { pal().dim });
            let mine = self.renaming.as_ref().is_some_and(|r| r.0 == d.id);
            let mut name = if mine { self.renaming.take().unwrap().1 } else { d.name.clone() };
            let edit = TextEdit::singleline(&mut name).char_limit(40).desired_width(200.0).frame(Frame::new().fill(if mine { pal().well } else { Color32::TRANSPARENT }).corner_radius(rd(8.0)).inner_margin(Margin::symmetric(8, 5)));
            let r = ui.add(edit).on_hover_text("Click to rename");
            if r.lost_focus() {
                state.remote.rename(&d.id, &name);
            } else if r.has_focus() {
                self.renaming = Some((d.id.clone(), name));
            }
            ui.label(RichText::new(if online { "Connected".into() } else { ago(d.seen) }).size(13.0).color(if online { pal().live } else { pal().faint }));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let r = icon_button(ui, icons::REMOVE, "Remove", 32.0);
                Popup::menu(&r).show(|ui| {
                    menu_fit(ui, 220.0, []);
                    if menu_row(ui, icons::REMOVE, "Remove it and its pages", false).clicked() {
                        state.remote.remove(&d.id);
                    }
                });
                let mut view = d.view_only;
                switch(ui, &mut view, pal().accent, "View only");
                ui.label(RichText::new("View only").size(13.5).color(pal().dim));
                if view != d.view_only {
                    state.remote.set_view_only(&d.id, view);
                }
            });
        });
    }
}

/// Always dark on white with a white margin, or cameras struggle.
fn qr(ui: &mut Ui, text: &str, size: f32) {
    let Ok(code) = QrCode::encode_text(text, QrCodeEcc::Medium) else { return };
    let n = code.size();
    // Whole pixels, so that every square is equally sharp.
    let dots = ui.pixels_per_point();
    let cell = (size * dots / (n + 8) as f32).floor().max(1.0) / dots;
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(cell * (n + 8) as f32), Sense::hover());
    r.widget_info(|| WidgetInfo::labeled(Role::Image, true, "QR code for pairing"));
    let rect = Rect::from_min_size((rect.min.to_vec2() * dots).round().to_pos2() / dots, rect.size());
    ui.painter().rect_filled(rect, 8.0, Color32::WHITE);
    let mut mesh = Mesh::default();
    for y in 0..n {
        for x in 0..n {
            if code.get_module(x, y) {
                let at = rect.min + vec2(x as f32 + 4.0, y as f32 + 4.0) * cell;
                mesh.add_colored_rect(Rect::from_min_size(at, Vec2::splat(cell)), Color32::BLACK);
            }
        }
    }
    ui.painter().add(mesh);
}
