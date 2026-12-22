//! The PDF page, opened from a `pdfDocument` step: the blocks of the document on the left, its pages in the middle,
//! the settings of the selected block and the example data on the right.
//!
//! A document is not a thing of its own in the project: it is the PDF steps of a flow. The page edits those steps
//! where they are (the same form as their card), adds, moves and removes them; the steps of the flow that are not PDF
//! blocks stay where they are and are not shown.
//!
//! The pages are laid out by the module the generated service runs (`sb_app::pdfpreview`): the lines are cut and the
//! pages broken as they will be. They are *drawn* by egui, with the font of the application and not Helvetica: the
//! letters differ, their places do not (each line is spread over the width Helvetica gives it). The values are
//! examples: the ones of the "Données d'exemple" panel for `input`, and for what the flow reads elsewhere an example of
//! its type. "Ouvrir le PDF" writes the real file, with the same values, and opens it in the reader of the desktop.

use std::collections::HashMap;
use std::rc::Rc;

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontFamily, FontId, Frame, Layout, Margin, Rect, RichText,
    Sense, Stroke, StrokeKind, Ui, Vec2,
};
use sb_app::pdfpreview::shapes::{Shape, decode};
use sb_app::pdfpreview::{self, Preview};
use sb_app::stepform;
use sb_model::{Project, Step};

use super::common::{empty, link, separator};
use super::steps::{Flow, Loc, list_mut, new_id};
use crate::app::{App, Page};
use crate::theme::*;
use crate::widgets::{faint, muted};

/// The blocks the page can add, in the order of its menu.
const KINDS: [&str; 7] = [
    "pdfText",
    "pdfColumns",
    "pdfTable",
    "pdfFields",
    "pdfImage",
    "pdfSeparator",
    "pdfRender",
];

struct Cache {
    project: Rc<Project>,
    sample: String,
    preview: Option<Rc<Preview>>,
}

/// The document open on the PDF page.
pub struct PdfEditor {
    service: usize,
    flow: Flow,
    /// The id of the `pdfDocument` step.
    doc: String,
    /// The id of the selected step.
    selected: Option<String>,
    /// 1 shows a page over the whole width.
    zoom: f32,
    /// The example of `input`, as JSON, as typed.
    sample: String,
    sample_error: Option<String>,
    cache: Option<Cache>,
    /// The images of the preview, by the hash of their file; none for a file that cannot be shown.
    textures: HashMap<u64, Option<egui::TextureHandle>>,
    /// The page to come back to.
    back: Page,
}

/// What a flow is made of: its steps, the schema of its `input`, and its name.
fn flow_of(p: &Project, service: usize, flow: Flow) -> Option<(&[Step], Option<String>, String)> {
    if let Flow::Shared(i) = flow {
        let f = p.fragments.get(i)?;
        return Some((&f.steps[..], None, f.name.clone()));
    }
    let svc = p.services.get(service)?;
    Some(match flow {
        Flow::Rpc(i) => {
            let r = svc.rpcs.get(i)?;
            (&r.steps[..], Some(r.request.clone()), r.name.clone())
        }
        Flow::Route(i) => {
            let r = svc.routes.get(i)?;
            (&r.steps[..], Some(r.request.clone()), r.name.clone())
        }
        Flow::Consumer(i) => {
            let c = svc.consumers.get(i)?;
            (
                &c.steps[..],
                p.topic(&c.topic).map(|t| t.message.clone()),
                c.name.clone(),
            )
        }
        Flow::Job(i) => {
            let j = svc.jobs.get(i)?;
            (&j.steps[..], None, j.name.clone())
        }
        Flow::Fragment(i) => {
            let f = svc.fragments.get(i)?;
            (&f.steps[..], None, f.name.clone())
        }
        Flow::Shared(_) => return None,
    })
}

fn flow_key(service: usize, flow: Flow) -> String {
    let (kind, i) = match flow {
        Flow::Rpc(i) => ("rpc", i),
        Flow::Route(i) => ("route", i),
        Flow::Consumer(i) => ("consumer", i),
        Flow::Job(i) => ("job", i),
        Flow::Fragment(i) => ("fragment", i),
        Flow::Shared(i) => ("shared", i),
    };
    format!("pdf-sample/{service}/{kind}/{i}")
}

fn default_sample(p: &Project, service: usize, flow: Flow) -> String {
    let value = flow_of(p, service, flow)
        .and_then(|(_, initial, _)| initial)
        .map(|m| pdfpreview::sample_input(p, &m))
        .unwrap_or_else(|| serde_json::json!({}));
    serde_json::to_string_pretty(&value).unwrap_or_default()
}

/// Opens the PDF page on the document the step `doc` starts, in a flow of service `service`.
pub fn open(app: &mut App, service: usize, flow: Flow, doc: &str) {
    let p = app.project();
    let id = egui::Id::unique(flow_key(service, flow));
    // The example typed for this flow earlier in the session is kept.
    let sample = app
        .ctx
        .data(|d| d.get_temp::<String>(id))
        .unwrap_or_else(|| default_sample(&p, service, flow));
    let back = match app.page {
        Page::Pdf => app.pdf_editor.as_ref().map_or(Page::Endpoint, |e| e.back),
        page => page,
    };
    app.pdf_editor = Some(PdfEditor {
        service,
        flow,
        doc: doc.to_string(),
        selected: Some(doc.to_string()),
        zoom: 1.0,
        sample,
        sample_error: None,
        cache: None,
        textures: HashMap::new(),
        back,
    });
    app.page = Page::Pdf;
}

/// Selects a block of the document open, by the id of its step.
pub fn select(app: &mut App, id: &str) {
    if let Some(ed) = app.pdf_editor.as_mut() {
        ed.selected = Some(id.to_string());
    }
}

/// Gives the example data of the document open: the JSON of `input`.
pub fn set_sample(app: &mut App, json: &str) {
    if let Some(ed) = app.pdf_editor.as_mut() {
        ed.sample = json.to_string();
    }
}

/// The first document of a flow, for whoever opens the page without a step in hand (the screenshots).
pub fn first_document(p: &Project, service: usize, flow: Flow) -> Option<String> {
    let (steps, _, _) = flow_of(p, service, flow)?;
    let mut found = None;
    for step in steps {
        step.walk(&mut |s| {
            if found.is_none() && matches!(s, Step::PdfDocument { .. }) {
                found = Some(s.id().to_string());
            }
        });
    }
    found
}

// ---- the blocks of the document -----------------------------------------------------------

/// A line of the list of blocks.
struct Entry {
    loc: Loc,
    index: usize,
    depth: usize,
    /// A step of the document, or the heading of a condition or a loop that holds some.
    step: Option<Step>,
    heading: String,
}

fn holds(step: &Step, doc_id: &str, name: &str) -> bool {
    let mut found = false;
    step.walk(&mut |s| found |= s.id() == doc_id || s.pdf_doc() == Some(name));
    found
}

fn collect(list: &[Step], loc: &Loc, depth: usize, doc_id: &str, name: &str, out: &mut Vec<Entry>) {
    for (index, step) in list.iter().enumerate() {
        match step {
            Step::Branch {
                then, otherwise, ..
            } if holds(step, doc_id, name) => {
                for (side, steps, heading) in [(false, then, "Si…"), (true, otherwise, "Sinon")] {
                    if steps.iter().any(|s| holds(s, doc_id, name)) {
                        out.push(Entry {
                            loc: loc.clone(),
                            index,
                            depth,
                            step: None,
                            heading: heading.into(),
                        });
                        collect(
                            steps,
                            &loc.inside_pub(side, index),
                            depth + 1,
                            doc_id,
                            name,
                            out,
                        );
                    }
                }
            }
            Step::ForEach { item, steps, .. } if holds(step, doc_id, name) => {
                out.push(Entry {
                    loc: loc.clone(),
                    index,
                    depth,
                    step: None,
                    heading: format!("Pour chaque {item}"),
                });
                collect(
                    steps,
                    &loc.inside_pub(false, index),
                    depth + 1,
                    doc_id,
                    name,
                    out,
                );
            }
            _ if step.id() == doc_id || step.pdf_doc() == Some(name) => out.push(Entry {
                loc: loc.clone(),
                index,
                depth,
                step: Some(step.clone()),
                heading: String::new(),
            }),
            _ => {}
        }
    }
}

/// The name the document has in the flow (`doc`).
fn doc_name(steps: &[Step], doc_id: &str) -> Option<String> {
    let mut name = None;
    for step in steps {
        step.walk(&mut |s| {
            if let Step::PdfDocument { id, bind, .. } = s
                && id == doc_id
            {
                name = Some(bind.clone());
            }
        });
    }
    name
}

fn kind_of(step: &Step) -> String {
    serde_json::to_value(step)
        .ok()
        .and_then(|v| v["type"].as_str().map(String::from))
        .unwrap_or_default()
}

/// What a block is called in the list: a word or two.
fn short_name(step: &Step) -> &'static str {
    match step {
        Step::PdfDocument { .. } => "Document",
        Step::PdfText { .. } => "Texte",
        Step::PdfColumns { .. } => "Deux colonnes",
        Step::PdfTable { .. } => "Tableau",
        Step::PdfFields { .. } => "Libellés et valeurs",
        Step::PdfImage { .. } => "Image",
        Step::PdfSeparator { kind, .. } => match kind {
            sb_model::PdfSeparatorKind::Space => "Espace",
            sb_model::PdfSeparatorKind::Line => "Trait",
            sb_model::PdfSeparatorKind::PageBreak => "Saut de page",
        },
        Step::PdfRender { .. } => "Fichier produit",
        _ => "Étape",
    }
}

/// A new block of this kind for the document `name`, with something to show.
fn new_block(kind: &str, name: &str, id: &str) -> Result<Step, String> {
    let step = stepform::blank(kind, id)?;
    let mut v = serde_json::to_value(&step).map_err(|e| e.to_string())?;
    v["doc"] = name.into();
    let literal = |text: &str| serde_json::json!({ "kind": "literal", "value": text });
    match kind {
        "pdfText" => v["text"] = literal("Nouveau texte"),
        "pdfColumns" => {
            v["left"] = literal("À gauche");
            v["right"] = literal("À droite");
        }
        "pdfFields" => {
            v["lines"] = serde_json::json!([{ "field": "Libellé", "value": literal("Valeur") }]);
        }
        "pdfTable" => {
            v["item"] = "ligne".into();
            v["columns"] = serde_json::json!([{ "header": "Colonne", "value": literal("Valeur") }]);
        }
        "pdfRender" => v["bind"] = "pdf".into(),
        _ => {}
    }
    serde_json::from_value(v).map_err(|e| e.to_string())
}

/// What the page asks once drawn.
enum Action {
    Select(String),
    /// Swaps the steps at two indexes of a list.
    Swap(Loc, usize, usize),
    Remove(Loc, usize, String),
    Add(&'static str),
    Back,
}

fn same_list(a: &Loc, b: &Loc) -> bool {
    a.nest == b.nest
}

fn blocks_list(ui: &mut Ui, entries: &[Entry], ed: &PdfEditor, action: &mut Option<Action>) {
    ui.spacing_mut().item_spacing.y = 4.0;
    for (i, e) in entries.iter().enumerate() {
        let Some(step) = &e.step else {
            ui.horizontal(|ui| {
                ui.add_space(12.0 * e.depth as f32);
                ui.label(faint(&e.heading));
            });
            continue;
        };
        let kind = kind_of(step);
        let is_doc = step.id() == ed.doc;
        // The neighbours it can change places with: the blocks of the same list of steps.
        let movable = |o: &Entry| {
            same_list(&o.loc, &e.loc) && o.step.as_ref().is_some_and(|s| s.id() != ed.doc)
        };
        let up = entries[..i]
            .iter()
            .rev()
            .find(|o| movable(o))
            .filter(|_| !is_doc);
        let down = entries[i + 1..]
            .iter()
            .find(|o| movable(o))
            .filter(|_| !is_doc);
        ui.horizontal(|ui| {
            ui.add_space(12.0 * e.depth as f32);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if !is_doc {
                    if ui
                        .small_button("✕")
                        .on_hover_text("Supprimer ce bloc")
                        .clicked()
                    {
                        *action = Some(Action::Remove(e.loc.clone(), e.index, step.id().into()));
                    }
                    if ui
                        .add_enabled(down.is_some(), egui::Button::new("↓").small())
                        .on_hover_text("Descendre")
                        .clicked()
                        && let Some(o) = down
                    {
                        *action = Some(Action::Swap(e.loc.clone(), e.index, o.index));
                    }
                    if ui
                        .add_enabled(up.is_some(), egui::Button::new("↑").small())
                        .on_hover_text("Monter")
                        .clicked()
                        && let Some(o) = up
                    {
                        *action = Some(Action::Swap(e.loc.clone(), e.index, o.index));
                    }
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                    crate::icons::paint(ui, &kind, rect, MUTED);
                    let text = format!(
                        "{}  {}",
                        short_name(step),
                        super::stepcards::summary_of(step, &kind)
                    );
                    let is = ed.selected.as_deref() == Some(step.id());
                    if ui
                        .add(egui::Button::selectable(is, text).truncate())
                        .on_hover_text(super::stepcards::title(&kind))
                        .clicked()
                    {
                        *action = Some(Action::Select(step.id().into()));
                    }
                });
            });
        });
    }
    ui.add_space(6.0);
    ui.menu_button("+ Ajouter un bloc", |ui| {
        for kind in KINDS {
            // One file is enough for most documents; a second `pdfRender` is added from the flow.
            let has_render = entries
                .iter()
                .any(|e| matches!(e.step, Some(Step::PdfRender { .. })));
            if kind == "pdfRender" && has_render {
                continue;
            }
            let title = super::stepcards::title(kind);
            if ui
                .button(title.strip_prefix("PDF : ").unwrap_or(title))
                .clicked()
            {
                *action = Some(Action::Add(kind));
                ui.close();
            }
        }
    });
}

// ---- the pages ----------------------------------------------------------------------------

fn family(bold: bool) -> FontFamily {
    if bold {
        FontFamily::Name(crate::fonts::BOLD.into())
    } else {
        FontFamily::Proportional
    }
}

fn hash(bytes: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

fn texture(
    ui: &Ui,
    textures: &mut HashMap<u64, Option<egui::TextureHandle>>,
    bytes: &[u8],
) -> Option<egui::TextureHandle> {
    let key = hash(bytes);
    textures
        .entry(key)
        .or_insert_with(|| {
            let image = image::load_from_memory(bytes).ok()?.to_rgba8();
            let size = [image.width() as usize, image.height() as usize];
            let pixels = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
            Some(ui.ctx().load_texture(
                format!("pdf-image-{key:x}"),
                pixels,
                egui::TextureOptions::LINEAR,
            ))
        })
        .clone()
}

/// One page, `scale` screen points per PDF point, with its top left corner at `origin`.
fn draw_page(
    ui: &Ui,
    preview: &Preview,
    page: usize,
    origin: egui::Pos2,
    scale: f32,
    textures: &mut HashMap<u64, Option<egui::TextureHandle>>,
) {
    let painter = ui.painter();
    let at = |x: f32, y: f32| origin + Vec2::new(x * scale, (preview.height - y) * scale);
    for shape in &preview.pages[page] {
        match shape {
            Shape::Text {
                line,
                x,
                y,
                width,
                size,
                bold,
                italic,
                color: (r, g, b),
            } => {
                let text = decode(line);
                let color = Color32::from_rgb(
                    (r * 255.0).round() as u8,
                    (g * 255.0).round() as u8,
                    (b * 255.0).round() as u8,
                );
                let layout = |shrink: f32, spacing: f32| {
                    let format = egui::TextFormat {
                        font_id: FontId::new(size * scale * shrink, family(*bold)),
                        color,
                        italics: *italic,
                        extra_letter_spacing: spacing,
                        ..Default::default()
                    };
                    painter.layout_job(egui::text::LayoutJob::single_section(text.clone(), format))
                };
                // The line takes the width Helvetica gives it: what is aligned stays aligned, what fits fits. The
                // font of the application is a little wider: every line is drawn a little smaller, by the same
                // amount, and what is left is spread between its letters.
                const NARROWER: f32 = 0.94;
                let mut galley = layout(NARROWER, 0.0);
                let count = text.chars().count().max(1) as f32;
                let limit = size * scale * 0.2;
                let spread = ((width * scale - galley.size().x) / count).clamp(-limit, limit);
                if spread.abs() > 0.01 {
                    galley = layout(NARROWER, spread);
                }
                // `y` is the baseline; a line of this font has its baseline about nine tenths of its size down.
                let top = at(*x, *y).y
                    - size * scale * 0.93
                    - (galley.size().y - size * scale * 1.2) / 2.0;
                painter.galley(egui::pos2(at(*x, *y).x, top), galley, color);
            }
            Shape::Fill {
                grey,
                x,
                y,
                width,
                height,
            } => {
                let rect =
                    Rect::from_min_size(at(*x, y + height), Vec2::new(*width, *height) * scale);
                painter.rect_filled(rect, 0.0, Color32::from_gray((grey * 255.0) as u8));
            }
            Shape::Rule { grey, x, y, width } => {
                painter.hline(
                    at(*x, *y).x..=at(x + width, *y).x,
                    at(*x, *y).y,
                    Stroke::new(
                        (0.5 * scale).max(0.5),
                        Color32::from_gray((grey * 255.0) as u8),
                    ),
                );
            }
            Shape::Image {
                index,
                x,
                y,
                width,
                height,
            } => {
                let rect =
                    Rect::from_min_size(at(*x, y + height), Vec2::new(*width, *height) * scale);
                let file = preview.images.get(*index).and_then(Option::as_ref);
                match file.and_then(|bytes| texture(ui, textures, bytes)) {
                    Some(t) => {
                        let uv = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                        painter.image(t.id(), rect, uv, Color32::WHITE);
                    }
                    None => {
                        painter.rect_filled(rect, 2.0, Color32::from_gray(217));
                        painter.text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            if file.is_some() {
                                "image (JPEG)"
                            } else {
                                "image"
                            },
                            FontId::proportional((rect.height() * 0.3).clamp(8.0, 14.0)),
                            Color32::from_gray(110),
                        );
                    }
                }
            }
        }
    }
}

/// The pages, one under the other. A click on a block selects it.
fn pages(ui: &mut Ui, preview: &Preview, ed: &mut PdfEditor, action: &mut Option<Action>) {
    let room = ui.available_width() - 40.0;
    let fit = (room / preview.width).clamp(0.2, 3.0);
    let scale = fit * ed.zoom;
    let size = Vec2::new(preview.width, preview.height) * scale;
    let width = ui.available_width().max(size.x + 40.0);
    ui.add_space(12.0);
    for page in 0..preview.pages.len() {
        let (outer, response) = ui.allocate_exact_size(Vec2::new(width, size.y), Sense::click());
        let rect = Rect::from_center_size(outer.center(), size);
        if !ui.is_rect_visible(rect) {
            ui.add_space(16.0);
            continue;
        }
        ui.painter().rect_filled(
            rect.translate(Vec2::new(0.0, 3.0)).expand(2.0),
            2.0,
            Color32::from_black_alpha(90),
        );
        ui.painter().rect_filled(rect, 0.0, Color32::WHITE);
        draw_page(ui, preview, page, rect.min, scale, &mut ed.textures);
        // The blocks of the page: the selected one framed, the one under the pointer too.
        let pointer = response.hover_pos();
        let mut hovered: Option<&str> = None;
        for block in &preview.blocks {
            for r in block.regions.iter().filter(|r| r.page == page) {
                let area = Rect::from_min_max(
                    rect.min + Vec2::new(preview.margin - 6.0, r.top - 2.0) * scale,
                    rect.min
                        + Vec2::new(preview.width - preview.margin + 6.0, r.bottom + 2.0) * scale,
                );
                let selected = ed.selected.as_deref() == Some(block.id.as_str());
                let under = pointer.is_some_and(|p| area.contains(p));
                if under {
                    hovered = Some(&block.id);
                }
                if selected {
                    ui.painter().rect_filled(area, 2.0, alpha(ACCENT, 20));
                    ui.painter().rect_stroke(
                        area,
                        2.0,
                        Stroke::new(1.5, ACCENT),
                        StrokeKind::Outside,
                    );
                } else if under {
                    ui.painter().rect_stroke(
                        area,
                        2.0,
                        Stroke::new(1.0, alpha(SERVICE, 180)),
                        StrokeKind::Outside,
                    );
                }
            }
        }
        if hovered.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if response.clicked() {
            // Outside any block: the document itself.
            *action = Some(Action::Select(hovered.unwrap_or(&ed.doc).to_string()));
        }
        ui.painter().text(
            egui::pos2(rect.center().x, rect.bottom() + 9.0),
            egui::Align2::CENTER_CENTER,
            format!("Page {} / {}", page + 1, preview.pages.len()),
            FontId::proportional(XS),
            FAINT,
        );
        ui.add_space(22.0);
    }
}

/// Writes the PDF of the preview to a file and opens it in the reader of the desktop.
fn open_file(app: &mut App, ui: &Ui, preview: &Preview) {
    match preview.bytes() {
        Ok(bytes) => {
            let path = std::env::temp_dir().join("service-builder-apercu.pdf");
            match std::fs::write(&path, bytes) {
                Ok(()) => ui
                    .ctx()
                    .open_url(egui::OpenUrl::new_tab(format!("file://{}", path.display()))),
                Err(e) => app.say(&format!("Le fichier n’a pas pu être écrit : {e}")),
            }
        }
        Err(e) => app.say(&format!("Le PDF n’a pas pu être produit : {e}")),
    }
}

fn center(
    app: &mut App,
    ui: &mut Ui,
    preview: Option<&Preview>,
    ed: &mut PdfEditor,
    action: &mut Option<Action>,
) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Aperçu").strong());
        if let Some(p) = preview {
            ui.label(muted(format!(
                "{} page{} · {} × {} mm",
                p.pages.len(),
                if p.pages.len() > 1 { "s" } else { "" },
                (p.width * 25.4 / 72.0).round(),
                (p.height * 25.4 / 72.0).round()
            )));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(p) = preview
                && ui
                    .button("Ouvrir le PDF")
                    .on_hover_text("Écrit le vrai fichier, avec les valeurs d’exemple, et l’ouvre dans le lecteur du bureau.")
                    .clicked()
            {
                open_file(app, ui, p);
            }
            if ui.small_button("+").on_hover_text("Agrandir").clicked() {
                ed.zoom = (ed.zoom * 1.25).min(4.0);
            }
            if ui
                .small_button(format!("{} %", (ed.zoom * 100.0).round()))
                .on_hover_text("Revenir à la largeur de la fenêtre")
                .clicked()
            {
                ed.zoom = 1.0;
            }
            if ui.small_button("−").on_hover_text("Réduire").clicked() {
                ed.zoom = (ed.zoom / 1.25).max(0.25);
            }
        });
    });
    ui.add_space(4.0);
    Frame::new()
        .fill(CODE_BG)
        .corner_radius(CornerRadius::same(8))
        .show(ui, |ui| {
            egui::ScrollArea::both()
                .id_salt("pdf-pages")
                .auto_shrink([false, false])
                .show(ui, |ui| match preview {
                    Some(p) => pages(ui, p, ed, action),
                    None => {
                        ui.add_space(24.0);
                        empty(ui, "Le document n’a pas pu être mis en page.");
                    }
                });
        });
}

// ---- the right column ---------------------------------------------------------------------

fn properties(app: &mut App, ui: &mut Ui, entries: &[Entry], ed: &PdfEditor) {
    ui.add_space(6.0);
    let entry = entries.iter().find(|e| {
        e.step
            .as_ref()
            .is_some_and(|s| Some(s.id()) == ed.selected.as_deref())
    });
    match entry.and_then(|e| e.step.as_ref().map(|s| (e, s))) {
        None => {
            ui.label(RichText::new("Bloc sélectionné").strong());
            ui.label(muted("Choisissez un bloc dans la liste ou sur la page."));
        }
        Some((e, step)) => {
            let kind = kind_of(step);
            ui.label(RichText::new(super::stepcards::title(&kind)).strong());
            ui.add_space(4.0);
            ui.push_id(("pdf-props", step.id()), |ui| {
                super::stepcards::form_of(app, ui, step, &e.loc, e.index);
            });
        }
    }
}

fn sample_panel(app: &mut App, ui: &mut Ui, ed: &mut PdfEditor, notes: &[String], width: f32) {
    ui.set_max_width(width);
    ui.label(RichText::new("Données d’exemple").strong());
    ui.label(muted(
        "Ce que vaut input dans l’aperçu, en JSON. Mettez-y une vraie facture pour juger la mise en page ; rien de ceci \
         n’est enregistré dans le projet. Ce que le flux lit ailleurs (base, autre service) est un exemple de son type.",
    ));
    let response = ui.add(
        egui::TextEdit::multiline(&mut ed.sample)
            .font(egui::FontId::monospace(SM))
            .desired_rows(10)
            .desired_width(f32::INFINITY),
    );
    if response.changed() {
        let id = egui::Id::unique(flow_key(ed.service, ed.flow));
        let text = ed.sample.clone();
        ui.ctx().data_mut(|d| d.insert_temp(id, text));
    }
    if let Some(e) = &ed.sample_error {
        ui.label(
            RichText::new(format!("JSON illisible : {e}"))
                .color(ERR)
                .size(SM),
        );
        ui.label(faint("L’aperçu garde les dernières valeurs lisibles."));
    }
    if link(ui, "Revenir à l’exemple généré").clicked() {
        ed.sample = default_sample(&app.project(), ed.service, ed.flow);
        let id = egui::Id::unique(flow_key(ed.service, ed.flow));
        ui.ctx().data_mut(|d| d.remove::<String>(id));
    }
    for note in notes {
        ui.label(RichText::new(note).color(WARN).size(SM));
    }
}

// ---- the page -----------------------------------------------------------------------------

fn missing(app: &mut App, ui: &mut Ui, text: &str, back: Page) {
    ui.add_space(24.0);
    ui.horizontal(|ui| {
        ui.add_space(24.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            empty(ui, text);
            if link(ui, "← Retour").clicked() {
                app.page = if back == Page::Pdf {
                    Page::Architecture
                } else {
                    back
                };
            }
        });
    });
}

/// The preview of the document, laid out again only when the project or the example changed.
fn preview_of(ed: &mut PdfEditor, p: &Rc<Project>) -> Option<Rc<Preview>> {
    let fresh = ed
        .cache
        .as_ref()
        .is_some_and(|c| Rc::ptr_eq(&c.project, p) && c.sample == ed.sample);
    if !fresh {
        let parsed = serde_json::from_str::<serde_json::Value>(&ed.sample);
        ed.sample_error = parsed.as_ref().err().map(ToString::to_string);
        // While the JSON is being typed, the pages keep the last values that could be read.
        if let (Err(_), Some(c)) = (&parsed, ed.cache.as_mut())
            && Rc::ptr_eq(&c.project, p)
        {
            c.sample = ed.sample.clone();
            return c.preview.clone();
        }
        let input = parsed.unwrap_or_else(|_| serde_json::json!({}));
        let preview = flow_of(p, ed.service, ed.flow).and_then(|(steps, initial, _)| {
            pdfpreview::build(p, initial.as_deref(), steps, &ed.doc, &input)
        });
        ed.cache = Some(Cache {
            project: p.clone(),
            sample: ed.sample.clone(),
            preview: preview.map(Rc::new),
        });
    }
    ed.cache.as_ref().and_then(|c| c.preview.clone())
}

/// The PDF page.
pub fn page(app: &mut App, ui: &mut Ui) {
    let Some(mut ed) = app.pdf_editor.take() else {
        return missing(app, ui, "Aucun document PDF ouvert.", Page::Architecture);
    };
    let p = app.project();
    let found = flow_of(&p, ed.service, ed.flow)
        .and_then(|(steps, _, label)| doc_name(steps, &ed.doc).map(|name| (steps, label, name)));
    let Some((steps, label, name)) = found else {
        // Deleted (or undone).
        return missing(app, ui, "Ce document PDF n’existe plus.", ed.back);
    };
    let root = Loc {
        service: ed.service,
        flow: ed.flow,
        nest: vec![],
    };
    let mut entries = vec![];
    collect(steps, &root, 0, &ed.doc, &name, &mut entries);
    let preview = preview_of(&mut ed, &p);
    let mut action = None;

    egui::Panel::left("pdf-blocks")
        .exact_size(crate::theme::side(ui, 330.0, 240.0))
        .resizable(false)
        .frame(
            Frame::new()
                .fill(PANEL)
                .inner_margin(Margin::symmetric(12, 14)),
        )
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            if link(ui, &format!("← {label}")).clicked() {
                action = Some(Action::Back);
            }
            ui.add_space(4.0);
            crate::widgets::section_title(ui, &format!("Document « {name} »"));
            ui.label(faint(
                "Les blocs, de haut en bas de la page. Ce sont les étapes PDF du flux : ses autres étapes ne bougent pas.",
            ));
            egui::ScrollArea::vertical()
                .id_salt("pdf-blocks")
                .auto_shrink([false, false])
                .show(ui, |ui| blocks_list(ui, &entries, &ed, &mut action));
        });

    egui::Panel::right("pdf-props")
        .exact_size(crate::theme::side(ui, 440.0, 320.0))
        .resizable(false)
        .frame(
            Frame::new()
                .fill(PANEL)
                .inner_margin(Margin::symmetric(16, 8)),
        )
        .show(ui, |ui| {
            let column = ui.available_width() - 12.0;
            // Both ways: a form with operations inside operations is wider than the column.
            egui::ScrollArea::both()
                .id_salt("pdf-props")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_max_width(ui.available_width() - 12.0);
                    properties(app, ui, &entries, &ed);
                    separator(ui);
                    let notes = preview
                        .as_ref()
                        .map(|p| p.notes.clone())
                        .unwrap_or_default();
                    ui.scope(|ui| sample_panel(app, ui, &mut ed, &notes, column));
                });
        });

    egui::CentralPanel::no_frame()
        .frame(Frame::new().inner_margin(Margin::same(12)))
        .show(ui, |ui| {
            center(app, ui, preview.as_deref(), &mut ed, &mut action)
        });

    let back = ed.back;
    match action {
        Some(Action::Select(id)) => ed.selected = Some(id),
        Some(Action::Swap(loc, a, b)) => app.edit(move |p| {
            if let Some(list) = list_mut(p, &loc).filter(|l| a < l.len() && b < l.len()) {
                list.swap(a, b);
            }
        }),
        Some(Action::Remove(loc, index, id)) => {
            if ed.selected.as_deref() == Some(id.as_str()) {
                ed.selected = Some(ed.doc.clone());
            }
            app.edit(move |p| {
                if let Some(list) =
                    list_mut(p, &loc).filter(|l| l.get(index).is_some_and(|s| s.id() == id))
                {
                    list.remove(index);
                }
            });
        }
        Some(Action::Add(kind)) => {
            // Under the selected block; without one, at the end of the document, above the step that renders it.
            let is =
                |e: &&Entry, id: Option<&str>| e.step.as_ref().map(Step::id) == id && id.is_some();
            let last = entries.iter().rev().find(|e| e.step.is_some());
            let at = entries
                .iter()
                .find(|e| is(e, ed.selected.as_deref()))
                .or(last)
                .map(|e| {
                    let before =
                        matches!(e.step, Some(Step::PdfRender { .. })) && kind != "pdfRender";
                    (e.loc.clone(), e.index + usize::from(!before))
                });
            let id = new_id();
            match (new_block(kind, &name, &id), at) {
                (Ok(step), Some((loc, index))) => {
                    ed.selected = Some(id);
                    app.edit(move |p| {
                        if let Some(list) = list_mut(p, &loc) {
                            list.insert(index.min(list.len()), step);
                        }
                    });
                }
                (Err(e), _) => app.say(&e),
                _ => {}
            }
        }
        Some(Action::Back) => {
            app.page = if back == Page::Pdf {
                Page::Architecture
            } else {
                back
            };
            return;
        }
        None => {}
    }
    app.pdf_editor = Some(ed);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn invoice() -> (Project, Loc, Vec<Entry>) {
        let mut p = sb_model::sample::orders();
        sb_model::sample::add_invoice_pdf(&mut p);
        let ri = p.services[0]
            .routes
            .iter()
            .position(|r| r.name == "invoice_pdf")
            .unwrap();
        let root = Loc {
            service: 0,
            flow: Flow::Route(ri),
            nest: vec![],
        };
        let mut entries = vec![];
        let (steps, _, _) = flow_of(&p, 0, root.flow).unwrap();
        collect(steps, &root, 0, "pd1", "doc", &mut entries);
        (p, root, entries)
    }

    #[test]
    fn the_blocks_of_a_document_are_the_pdf_steps_of_its_flow_in_order() {
        let (p, root, entries) = invoice();
        assert_eq!(first_document(&p, 0, root.flow).as_deref(), Some("pd1"));
        let (steps, initial, label) = flow_of(&p, 0, root.flow).unwrap();
        assert_eq!(label, "invoice_pdf");
        assert_eq!(initial.as_deref(), Some("InvoicePdfBody"));
        assert_eq!(doc_name(steps, "pd1").as_deref(), Some("doc"));
        assert_eq!(doc_name(steps, "nope"), None);
        // The document first, the step that renders it last; the logo is inside a condition, under its heading.
        let first = entries.first().and_then(|e| e.step.as_ref()).unwrap();
        assert!(matches!(first, Step::PdfDocument { .. }));
        let last = entries.last().and_then(|e| e.step.as_ref()).unwrap();
        assert!(matches!(last, Step::PdfRender { .. }));
        let heading = entries.iter().position(|e| e.step.is_none()).unwrap();
        assert_eq!(entries[heading].heading, "Si…");
        let inside = &entries[heading + 1];
        assert_eq!(inside.depth, 1);
        assert!(matches!(inside.step, Some(Step::PdfImage { .. })));
        assert_eq!(inside.loc.nest, [(false, entries[heading].index)]);
        // Every entry is where it says: its list holds its step at its index.
        let mut copy = p.clone();
        for e in entries.iter().filter(|e| e.step.is_some()) {
            let list = list_mut(&mut copy, &e.loc).unwrap();
            assert_eq!(list[e.index].id(), e.step.as_ref().unwrap().id());
        }
        // The steps that respond are not blocks.
        assert!(
            entries
                .iter()
                .all(|e| e.step.as_ref().is_none_or(|s| s.pdf_doc() == Some("doc")))
        );
    }

    #[test]
    fn a_new_block_of_every_kind_leaves_the_project_valid() {
        for kind in KINDS {
            let (mut p, root, entries) = invoice();
            let step = new_block(kind, "doc", "n1").unwrap();
            assert_eq!(step.pdf_doc(), Some("doc"), "{kind}");
            assert_eq!(kind_of(&step), kind);
            assert_ne!(short_name(&step), "Étape", "{kind}");
            // Above the step that renders the document.
            let render = entries.last().unwrap();
            list_mut(&mut p, &root).unwrap().insert(render.index, step);
            let errors: Vec<_> = sb_model::validate(&p)
                .into_iter()
                .filter(|d| d.severity == sb_model::Severity::Error)
                .collect();
            // A table has no rows to read yet: the author chooses the list.
            let expected: &[&str] = match kind {
                "pdfTable" => &[
                    "E_PDF_ROWS",
                    "E_PDF_COLUMNS",
                    "E_UNKNOWN_PATH",
                    "E_PDF_VALUE",
                ],
                "pdfImage" => &["E_UNKNOWN_PATH"],
                "pdfRender" => &["E_VAR_SHADOW"],
                _ => &[],
            };
            assert!(
                errors.iter().all(|d| expected.contains(&d.code.as_str())),
                "{kind}: {errors:?}"
            );
        }
    }
}
