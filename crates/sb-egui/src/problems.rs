//! The problems panel at the bottom: a chevron, the title and the counts; it opens on the list, whose height is
//! dragged from the top edge. Each problem says where it is in words (`locate`), and a click goes there.

use eframe::egui::{self, Frame, Margin, RichText, Sense, Stroke};
use sb_model::Severity;

use crate::app::App;
use crate::icons::icon;
use crate::theme::*;

pub fn panel(app: &mut App, ui: &mut egui::Ui) {
    let a = app.analysis();
    let errors = a
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();
    let warnings = a.diagnostics.len() - errors;
    let project = app.project();
    let mut go = None;
    // Open, it is as high as the user drags it; closed, as its title (another panel: a height of its own).
    let panel = if app.problems_open {
        egui::Panel::bottom("problems-open")
            .resizable(true)
            .default_size(240.0)
            .size_range(110.0..=(ui.available_height() - 160.0).max(110.0))
    } else {
        egui::Panel::bottom("problems").resizable(false)
    };
    panel
        .frame(Frame::new().fill(PANEL).stroke(Stroke::new(1.0, BORDER)))
        .show(ui, |ui| {
            let head = Frame::new()
                .inner_margin(Margin::symmetric(14, 7))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        ui.add(icon(
                            if app.problems_open { "down" } else { "right" },
                            13.0,
                            FAINT,
                        ));
                        ui.label(RichText::new("Problèmes").font(bold(BASE)).color(TEXT));
                        let count = |ui: &mut egui::Ui, n: String, icon_name: &str, color| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui.add(icon(icon_name, 12.0, color));
                                ui.label(RichText::new(n).font(semibold(SM)).color(color));
                            });
                        };
                        if errors > 0 {
                            count(ui, errors.to_string(), "error", ERR);
                        }
                        if warnings > 0 {
                            count(ui, warnings.to_string(), "warn", WARN);
                        }
                        if errors == 0 && warnings == 0 {
                            count(ui, "Aucun problème".into(), "ok", OK);
                        }
                    });
                })
                .response
                .interact(Sense::click());
            if head.clicked() {
                app.problems_open = !app.problems_open;
            }
            if app.problems_open {
                ui.separator();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        Frame::new()
                            .inner_margin(Margin::symmetric(16, 6))
                            .show(ui, |ui| {
                                if a.diagnostics.is_empty() {
                                    ui.label(RichText::new("Aucun problème").color(MUTED));
                                }
                                for d in &a.diagnostics {
                                    let (mark, color) = match d.severity {
                                        Severity::Error => ("Erreur", ERR),
                                        Severity::Warning => ("Avertissement", WARN),
                                    };
                                    ui.label(
                                        RichText::new(format!("{mark} · {}", d.code))
                                            .color(color)
                                            .font(bold(BASE)),
                                    );
                                    ui.label(&d.message);
                                    let place = crate::locate::place(&project, &d.path);
                                    if place.target == crate::locate::Target::Nowhere {
                                        ui.label(RichText::new(place.text()).color(MUTED));
                                    } else if crate::pages::common::link(ui, &place.text())
                                        .on_hover_text("Aller à cet élément")
                                        .clicked()
                                    {
                                        go = Some(place.target);
                                    }
                                    ui.label(
                                        RichText::new(&d.path).font(mono(XS + 1.0)).color(FAINT),
                                    );
                                    ui.add_space(6.0);
                                }
                            });
                    });
            }
        });
    if let Some(target) = go {
        crate::locate::go(app, &target);
    }
}
