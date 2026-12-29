//! Exporting all settings to a file, and importing them again.
use super::*;
use crate::backup::{self, Choice, Found, Here, Part, Stage};

#[derive(Default)]
pub(super) struct Moving {
    /// While the user decides what to export: how many sound files there are and
    /// how large they are, and whether they come along.
    export: Option<(usize, u64, bool)>,
    choice: Choice,
    /// What the outlook was worked out for, and what came out.
    outlook: Option<(Choice, Vec<String>, Vec<String>)>,
    /// When the last import was, and whether it was undone. Read once.
    earlier: Option<Option<(u64, bool)>>,
}

fn autostart() -> bool {
    #[cfg(all(windows, not(test)))]
    return crate::win::system::autostart();
    #[cfg(any(not(windows), test))]
    false
}

/// "2026-12-29"
fn today() -> String {
    #[cfg(windows)]
    {
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        format!("{}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay)
    }
    #[cfg(not(windows))]
    String::new()
}

fn list(ui: &mut Ui, title: &str, lines: &[String], glyph_: &str, color: Color32) {
    if lines.is_empty() {
        return;
    }
    ui.add_space(4.0);
    ui.label(RichText::new(title).font(strong(14.0)));
    for l in lines {
        ui.horizontal_top(|ui| {
            glyph(ui, glyph_, 15.0, color);
            ui.add(Label::new(RichText::new(l).size(13.0).color(pal().dim)).wrap());
        });
    }
}

impl App {
    pub(super) fn moving_card(&mut self, ui: &mut Ui) {
        let earlier = *self.moving.earlier.get_or_insert_with(|| backup::earlier(&self.state));
        card(ui, |ui| {
            heading(ui, icons::SAVE, "Export and import", "All settings in one file, to keep as a backup or to take to another PC.", pal().accent, |_| {});
            ui.horizontal(|ui| {
                if button(ui, icons::EXPORT, "Export\u{2026}", Look::Main).clicked() {
                    let (n, size) = backup::audio(&self.state);
                    self.moving.export = Some((n, size, true));
                }
                if button(ui, icons::FOLDER, "Import\u{2026}", Look::Plain).clicked() {
                    self.choose_settings();
                }
            });
            let Some((then, undone)) = earlier else { return };
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let (label, hint) = if undone {
                    ("Use the imported settings again", "The import is undone. You can go back and forth.")
                } else {
                    ("Undo the import", "Everything goes back to how it was before the import. You can go back and forth.")
                };
                if button(ui, icons::UNDO, label, Look::Plain).on_hover_text(hint).clicked() {
                    let r = backup::swap(&self.state, autostart());
                    self.moving.earlier = None;
                    match r {
                        Ok(true) => self.say(ui, icons::CHECK, "Everything is as it was before the import."),
                        Ok(false) => self.say(ui, icons::CHECK, "The imported settings are back."),
                        Err(e) => self.say(ui, icons::WARN, e),
                    }
                }
                if button(ui, "", "Forget it", Look::Quiet).on_hover_text("Keeps the settings as they are now and deletes the backup of the others.").clicked() {
                    backup::forget(&self.state);
                    self.moving.earlier = None;
                }
                ui.label(RichText::new(format!("Saved {}", crate::remote::ago(then))).size(13.0).color(pal().dim));
            });
        });
    }

    fn choose_settings(&mut self) {
        #[cfg(windows)]
        {
            let state = self.state.clone();
            let kind = crate::win::pick::Kind { name: "SiR Audio settings", files: "*.siraudio" };
            crate::win::pick::open("Import settings", kind, false, move |files| files.into_iter().take(1).for_each(|f| backup::start_look(&state, f)));
        }
    }

    pub(super) fn moving_windows(&mut self, ui: &mut Ui, c: &Config) {
        self.export_window(ui);
        match self.state.moving.stage() {
            Stage::Idle => {}
            Stage::Busy(what) => {
                Modal::new(Id::unique("moving busy")).show(ui.ctx(), |ui| {
                    ui.set_width(320.0);
                    ui.horizontal(|ui| {
                        ui.add(Spinner::new().size(20.0).color(pal().accent));
                        ui.label(what);
                    });
                    ui.add_space(6.0);
                    if button(ui, "", "Cancel", Look::Plain).clicked() {
                        self.state.moving.cancel();
                    }
                });
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            }
            Stage::Ready(f) => self.import_window(ui, c, f),
            Stage::Done(notes) => {
                self.moving.earlier = None;
                let shown = Modal::new(Id::unique("moving done")).show(ui.ctx(), |ui| {
                    ui.set_width(440.0);
                    heading(ui, icons::CHECK, "The settings are in", "", pal().accent, |_| {});
                    ui.label("To go back, choose \u{201c}Undo the import\u{201d} in Settings, General.");
                    ScrollArea::vertical().max_height(260.0).show(ui, |ui| list(ui, "Good to know", &notes, icons::INFO, pal().warn));
                    ui.add_space(8.0);
                    button(ui, "", "Done", Look::Main).clicked()
                });
                if shown.inner || shown.should_close() {
                    self.state.moving.set(Stage::Idle);
                }
            }
            Stage::Failed(why) => {
                let shown = Modal::new(Id::unique("moving failed")).show(ui.ctx(), |ui| {
                    ui.set_width(400.0);
                    heading(ui, icons::WARN, "That didn't work", "", pal().warn, |_| {});
                    ui.label(why);
                    ui.add_space(8.0);
                    button(ui, "", "Close", Look::Main).clicked()
                });
                if shown.inner || shown.should_close() {
                    self.state.moving.set(Stage::Idle);
                }
            }
        }
    }

    fn export_window(&mut self, ui: &mut Ui) {
        let Some((n, size, mut with)) = self.moving.export else { return };
        let mut answer = None;
        let shown = Modal::new(Id::unique("export")).show(ui.ctx(), |ui| {
            ui.set_width(440.0);
            heading(ui, icons::EXPORT, "Export all settings", "", pal().accent, |_| {});
            ui.label("Channels, mics, effects, presets, apps, shortcuts, voices, soundboard, appearance, dashboard pages and everything else.");
            ui.add_space(4.0);
            if n > 0 {
                let label = format!("With the audio of {n} sound{}, {}", if n == 1 { "" } else { "s" }, backup::size(size));
                switch_row(ui, &mut with, pal().accent, &label);
                if !with {
                    caption(ui, "Smaller, but on another PC the sounds are left out.");
                }
            }
            caption(ui, "Phones and tablets that are paired, logs and anything that identifies this PC stay out. The names of your devices and apps are in it.");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if button(ui, icons::SAVE, "Save\u{2026}", Look::Main).clicked() {
                    answer = Some(true);
                }
                if button(ui, "", "Cancel", Look::Plain).clicked() {
                    answer = Some(false);
                }
                ui.label(RichText::new(format!("About {}", backup::size(60_000 + if with { size } else { 0 }))).size(13.0).color(pal().dim));
            });
        });
        self.moving.export = Some((n, size, with));
        if shown.should_close() {
            answer = answer.or(Some(false));
        }
        if let Some(yes) = answer {
            self.moving.export = None;
            #[cfg(windows)]
            if yes {
                let state = self.state.clone();
                let kind = crate::win::pick::Kind { name: "SiR Audio settings", files: "*.siraudio" };
                crate::win::pick::save("Export settings", kind, format!("SiR Audio settings {}.{}", today(), backup::ENDING), backup::ENDING, move |p| {
                    backup::start_export(&state, p, with, autostart());
                });
            }
            let _ = (yes, today as fn() -> String);
        }
    }

    fn import_window(&mut self, ui: &mut Ui, c: &Config, f: Box<Found>) {
        let here = Here::of(&self.state, autostart());
        if self.moving.outlook.as_ref().is_none_or(|o| o.0 != self.moving.choice) {
            let (windows, notes) = f.outlook(c, &self.moving.choice, &here);
            self.moving.outlook = Some((self.moving.choice.clone(), windows, notes));
        }
        let mut answer = None;
        let tall = (ui.ctx().content_rect().height() - 190.0).max(200.0);
        let shown = Modal::new(Id::unique("import")).show(ui.ctx(), |ui| {
            ui.set_width(540.0);
            let hint = format!("Saved {} by SiR Audio {}", crate::remote::ago(f.made), f.version);
            heading(ui, icons::FOLDER, "Import settings", &hint, pal().accent, |_| {});
            ScrollArea::vertical().max_height(tall).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                let choice = &mut self.moving.choice;
                let mut all = choice.parts.len() == Part::ALL.len();
                if switch_row(ui, &mut all, pal().accent, "Everything") {
                    choice.parts = if all { Part::ALL.to_vec() } else { Vec::new() };
                }
                ui.separator();
                for p in Part::ALL {
                    let mut on = choice.has(p);
                    ui.horizontal(|ui| {
                        if switch_row(ui, &mut on, pal().accent, p.label()) {
                            choice.parts.retain(|x| *x != p);
                            if on {
                                choice.parts.push(p);
                            }
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let add = match p {
                                Part::Voices => Some(&mut choice.add_voices),
                                Part::Sounds => Some(&mut choice.add_sounds),
                                _ => None,
                            };
                            if let (Some(add), true) = (add, on) {
                                segments(ui, add, &[(false, "", "Replace mine"), (true, "", "Add to mine")], 210.0, pal().accent);
                            }
                            ui.add(Label::new(RichText::new(f.count(p)).size(13.0).color(pal().dim)).truncate());
                        });
                    });
                }
                if let Some((_, windows, notes)) = &self.moving.outlook {
                    list(ui, "This changes in Windows", windows, icons::INFO, pal().accent);
                    list(ui, "Different on this PC", notes, icons::WARN, pal().warn);
                }
                caption(ui, "What you choose replaces what is here. Your settings are backed up first, so you can go back with one click. The dashboard for phones and tablets stays as it is, on or off.");
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_enabled_ui(!self.moving.choice.parts.is_empty(), |ui| {
                    if button(ui, icons::CHECK, "Import", Look::Main).clicked() {
                        answer = Some(true);
                    }
                });
                if button(ui, "", "Cancel", Look::Plain).clicked() {
                    answer = Some(false);
                }
            });
        });
        if shown.should_close() {
            answer = answer.or(Some(false));
        }
        if let Some(yes) = answer {
            let choice = std::mem::take(&mut self.moving.choice);
            self.moving.outlook = None;
            if yes {
                backup::start_apply(&self.state, f, choice, here);
            } else {
                self.state.moving.set(Stage::Idle);
            }
        }
    }
}
