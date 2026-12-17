//! The Agents page: the `sb` commands an AI agent drives the project with, the markdown kit that teaches them, and
//! the reports of the agents.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, CornerRadius, Frame, Margin, RichText, Stroke, Ui, Vec2};
use sb_app::feedback::{Feedback, ReportStatus};

use crate::app::App;
use crate::fonts::Weight;
use crate::theme::{self, BORDER, MUTED, PANEL};
use crate::widgets;

/// An AI client may write the files at any time: they are read again after this delay.
const REFRESH: Duration = Duration::from_millis(1500);

/// What is read from the disk (the feedback file), kept between frames.
struct Cache {
    path: PathBuf,
    read: Instant,
    feedback: Result<Feedback, String>,
}

#[derive(Default)]
pub struct AgentsState {
    cache: Option<Rc<Cache>>,
}

/// This program, which answers the `sb` commands too: what an agent runs where `sb` is not installed. An AppImage
/// runs from a temporary mount, so its own path is what `APPIMAGE` holds.
pub fn program() -> Result<String, String> {
    // The AppImage this process runs from (`APPIMAGE`); any other install (`cargo run`, a binary) is its own path.
    if let Some(appimage) = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
    {
        return Ok(appimage.display().to_string());
    }
    std::env::current_exe()
        .map(|p| p.display().to_string())
        .map_err(|e| format!("cannot locate the program: {e}"))
}

/// Quotes a word for a POSIX shell only when it needs it.
fn shell_quote(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c));
    if plain {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

fn read_cache(path: &Path) -> Cache {
    Cache {
        path: path.to_path_buf(),
        read: Instant::now(),
        feedback: sb_app::feedback::load(path),
    }
}

fn small_title(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(
        RichText::new(text.to_uppercase())
            .size(theme::SM)
            .color(MUTED)
            .bold()
            .extra_letter_spacing(0.8),
    );
    ui.add_space(2.0);
}

fn framed<R>(ui: &mut Ui, fill: Color32, margin: Margin, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(margin)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// A titled block with a `Copier` button and the text in a monospaced body.
fn copy_block(ui: &mut Ui, title: &str, text: &str, copied: &mut bool) {
    framed(ui, PANEL, Margin::ZERO, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        Frame::new()
            .inner_margin(Margin {
                left: 12,
                right: 6,
                top: 6,
                bottom: 6,
            })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(title).bold());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::ghost(ui, "copy", "Copier", "").clicked() {
                            ui.ctx().copy_text(text.to_string());
                            *copied = true;
                        }
                    });
                });
            });
        let y = ui.cursor().top();
        ui.painter()
            .hline(ui.max_rect().x_range(), y, Stroke::new(1.0, BORDER));
        Frame::new()
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(
                    egui::Label::new(
                        RichText::new(text)
                            .font(theme::mono(theme::SM))
                            .line_height(Some(19.5)),
                    )
                    .wrap_mode(egui::TextWrapMode::Wrap)
                    .selectable(true),
                );
            });
    });
    ui.add_space(10.0);
}

pub fn page(app: &mut App, ui: &mut Ui) {
    let path = app.state.path.clone();

    // Reads from the disk again only when the project changed or after a short delay.
    let stale = |c: &Cache| path.as_deref() != Some(c.path.as_path()) || c.read.elapsed() > REFRESH;
    if let Some(p) = &path {
        if app.agents.cache.as_ref().is_none_or(|c| stale(c)) {
            app.agents.cache = Some(Rc::new(read_cache(p)));
        }
        app.ctx.request_repaint_after(REFRESH);
    } else {
        app.agents.cache = None;
    }
    let cache = app.agents.cache.clone();

    let command = program().unwrap_or_else(|e| e);
    let mut say: Option<String> = None;
    let mut fail: Option<String> = None;
    let mut invalidate = false;
    let mut open: Option<String> = None;

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let full = ui.max_rect();
            let w = 812.0_f32.min(full.width() - 48.0).max(200.0);
            let x = full.center().x - w / 2.0;
            let rect = egui::Rect::from_min_size(
                egui::pos2(x, full.top() + 28.0),
                Vec2::new(w, full.height()),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                ui.set_width(w);
                ui.spacing_mut().item_spacing.y = 16.0;

                // ---- heading ----
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.label(RichText::new("Agents IA").size(theme::XL).bold());
                    ui.label(widgets::muted(
                        "Un agent (Claude Code, Codex…) pilote Service Builder en ligne de commande, sans rien \
                         configurer : il lance sb pour lire, modifier, valider, versionner et exporter le projet. \
                         Chaque commande relit le fichier du projet et chaque modification l’y écrit.",
                    ).line_height(Some(theme::lh(theme::BASE))));
                });

                // ---- what to give the agent ----
                // A project that has a file is named; one that was never saved is reached with `sb use`.
                let describe = match &path {
                    Some(p) => ["sb", "describe", "-p", &p.display().to_string()]
                        .map(shell_quote)
                        .join(" "),
                    None => "sb projects".to_string(),
                };
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    small_title(ui, "Mise en route");
                    let mut copied = false;
                    copy_block(
                        ui,
                        "Installer les agents, skills, règles et commandes dans le dépôt de l’agent",
                        "sb kit install",
                        &mut copied,
                    );
                    copy_block(
                        ui,
                        "Travailler sur ce projet",
                        &describe,
                        &mut copied,
                    );
                    copy_block(
                        ui,
                        "Si sb n’est pas installé : ce programme répond aux mêmes commandes",
                        &[command.as_str(), "help"].map(shell_quote).join(" "),
                        &mut copied,
                    );
                    if copied {
                        say = Some("Copié".into());
                    }
                });

                // ---- commands ----
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    small_title(ui, "Commandes");
                    framed(ui, PANEL, Margin::ZERO, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for (i, command) in sb_app::cli::COMMANDS.iter().enumerate() {
                            if i > 0 {
                                ui.painter().hline(
                                    ui.max_rect().x_range(),
                                    ui.cursor().top(),
                                    Stroke::new(1.0, BORDER),
                                );
                            }
                            Frame::new()
                                .inner_margin(Margin::symmetric(12, 8))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal_top(|ui| {
                                        ui.spacing_mut().item_spacing.x = 12.0;
                                        ui.allocate_ui(Vec2::new(190.0, 0.0), |ui| {
                                            ui.set_width(190.0);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(format!(
                                                        "sb {} {}",
                                                        command.name, command.args
                                                    ))
                                                    .font(theme::mono(theme::SM)),
                                                )
                                                .wrap_mode(egui::TextWrapMode::Wrap),
                                            );
                                        });
                                        ui.vertical(|ui| {
                                            ui.set_width(ui.available_width());
                                            ui.label(widgets::muted(command.about).line_height(Some(theme::lh(theme::BASE))));
                                        });
                                    });
                                });
                        }
                    });
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(
                            "Les modifications d’un agent sont écrites dans le fichier du projet. L’application \
                             le recharge quand la fenêtre reprend le focus, sauf si des modifications non \
                             enregistrées sont en cours.",
                        )
                        .size(theme::SM)
                        .color(MUTED),
                    );
                });

                // ---- the reports of the agents ----
                if let (Some(path), Some(cache)) = (&path, &cache) {
                    match &cache.feedback {
                        Err(e) => {
                            ui.label(e);
                        }
                        Ok(feedback) => {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 8.0;
                                small_title(ui, "Suggestions des agents");
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 12.0;
                                    if widgets::switch(ui, feedback.enabled).clicked() {
                                        invalidate = true;
                                        if let Err(e) = sb_app::feedback::set_enabled(
                                            path,
                                            !feedback.enabled,
                                        ) {
                                            fail = Some(e);
                                        }
                                    }
                                    ui.label(format!(
                                        "Demander un rapport à l’agent toutes les {} commandes",
                                        sb_app::feedback::REPORT_EVERY
                                    ));
                                });
                                for report in &feedback.reports {
                                    widgets::card(ui, |ui| {
                                        ui.spacing_mut().item_spacing.y = 4.0;
                                        let opened = if report.status == ReportStatus::Opened {
                                            " (issue ouverte)"
                                        } else {
                                            ""
                                        };
                                        let summary = if report.summary.is_empty() {
                                            "Rapport"
                                        } else {
                                            &report.summary
                                        };
                                        ui.label(format!("#{} · {summary}{opened}", report.id));
                                        for s in &report.suggestions {
                                            ui.label(format!("• {} {}", s.title, s.details));
                                        }
                                        ui.horizontal(|ui| {
                                            if widgets::button(ui, "", "Ouvrir l'issue GitHub")
                                                .clicked()
                                            {
                                                invalidate = true;
                                                match sb_app::feedback::issue_url_for(
                                                    path, report.id,
                                                ) {
                                                    Ok(url) => open = Some(url),
                                                    Err(e) => fail = Some(e),
                                                }
                                            }
                                            if widgets::button(ui, "", "Ignorer").clicked() {
                                                invalidate = true;
                                                if let Err(e) =
                                                    sb_app::feedback::dismiss(path, report.id)
                                                {
                                                    fail = Some(e);
                                                }
                                            }
                                        });
                                    });
                                }
                            });
                        }
                    }
                }
                ui.add_space(24.0);
            });
        });

    if invalidate {
        app.agents.cache = None;
    }
    if let Some(url) = open {
        crate::files::open_url(app, &url);
    }
    if let Some(t) = say {
        app.say(&t);
    }
    if let Some(e) = fail {
        app.fail(&e);
    }
}
