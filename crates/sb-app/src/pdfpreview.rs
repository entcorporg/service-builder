//! The preview of a PDF document of a flow: its steps are played with example values, by the module the generated
//! service runs (`sb_codegen::runtime_pdf`), so the lines are cut and the pages broken exactly as they will be.
//!
//! What a preview cannot know is said rather than guessed: a value read from a database or another service is an
//! example of its type (`‹name›` for a text, a number for a number, three elements for a list); a condition is not
//! evaluated (its `then` side is played, or the other one when only that one adds to the document); an operation
//! the preview does not compute is written `‹operation›`; an image that is not in the example data is a grey box.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use sb_codegen::runtime_pdf::{Align, Column, Document, Format, Shape, Style};
use sb_model::typing::{TemplatePart, parse_template};
use sb_model::{Expr, FieldType, Func, PdfAlign, PdfFormat, PdfSeparatorKind, Project, Step};
use serde_json::{Map, Value, json};

use crate::scope::{Var, variables};

/// What a page of the preview is made of.
pub mod shapes {
    pub use sb_codegen::runtime_pdf::{Shape, decode};
}

/// A grey image three times as wide as high, for an image the example data does not hold.
const PLACEHOLDER: &str = "iVBORw0KGgoAAAANSUhEUgAAAAYAAAACCAAAAABeNvKCAAAADklEQVR4nGO4CQYMEAoAR0IKLbZFwMgAAAAASUVORK5CYII=";
/// A loop is played this many times at most.
const MAX_TURNS: usize = 200;

/// A part of a page a block takes: from `top` to `bottom`, in points from the top of page `page` (from 0).
#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    pub page: usize,
    pub top: f32,
    pub bottom: f32,
}

/// Where a step drew: once, or once per turn of the loop it is in.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub id: String,
    pub regions: Vec<Region>,
}

pub struct Preview {
    /// The size of a page, in points.
    pub width: f32,
    pub height: f32,
    /// The margin of the pages, in points.
    pub margin: f32,
    /// What each page shows.
    pub pages: Vec<Vec<Shape>>,
    pub blocks: Vec<Block>,
    /// The file of each image drawn (PNG or JPEG), in the order of [`Shape::Image`]; none for the grey box.
    pub images: Vec<Option<Vec<u8>>>,
    /// What went wrong while the document was played (an image too large, too many pages).
    pub notes: Vec<String>,
    document: Document,
}

impl Preview {
    /// The PDF file of the preview.
    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        self.document.bytes().map_err(|e| e.to_string())
    }
}

// ---- example values -----------------------------------------------------------------------

fn scalar_sample(ty: &FieldType, name: &str, n: usize) -> Value {
    let k = n as i64 + 1;
    match ty {
        FieldType::String => json!(format!("‹{name}›")),
        FieldType::Bool => json!(true),
        FieldType::Int32 => json!(k),
        FieldType::Int64 => json!(12_500 * k),
        FieldType::Float | FieldType::Double => json!(12.5 * k as f64),
        FieldType::Bytes => json!(""),
        FieldType::Timestamp => json!("2026-01-15T10:30:00Z"),
        FieldType::Uuid => json!("3f2b6c1e-8a4d-4f7b-9c21-5d0e7a1b2c3d"),
        _ => json!({}),
    }
}

fn message_sample(p: &Project, name: &str, depth: usize, n: usize) -> Value {
    let mut out = Map::new();
    if depth > 4 {
        return Value::Object(out);
    }
    if let Some(m) = p.message(name) {
        for f in &m.fields {
            let one = |i: usize| match &f.ty {
                FieldType::Message { name } => message_sample(p, name, depth + 1, i),
                ty => scalar_sample(ty, &f.name, i),
            };
            let value = if f.repeated {
                Value::Array((0..3).map(one).collect())
            } else {
                one(n)
            };
            out.insert(f.name.clone(), value);
        }
    }
    Value::Object(out)
}

/// Example data for a schema: what `input` holds when the flow is previewed, until the author gives their own.
pub fn sample_input(p: &Project, message: &str) -> Value {
    message_sample(p, message, 0, 0)
}

/// An example of a type as the scope writes it (`liste de optionnel string`, `OrderView`).
fn label_sample(p: &Project, label: &str, name: &str) -> Value {
    if let Some(rest) = label.strip_prefix("liste de ") {
        return Value::Array(
            (0..3)
                .map(|i| one_sample(p, rest.strip_prefix("optionnel ").unwrap_or(rest), name, i))
                .collect(),
        );
    }
    one_sample(
        p,
        label.strip_prefix("optionnel ").unwrap_or(label),
        name,
        0,
    )
}

fn one_sample(p: &Project, label: &str, name: &str, n: usize) -> Value {
    match serde_json::from_value::<FieldType>(json!({ "kind": label })) {
        Ok(ty) if !ty.is_message() => scalar_sample(&ty, name, n),
        _ if p.message(label).is_some() => message_sample(p, label, 1, n),
        _ => json!(format!("‹{name}›")),
    }
}

// ---- the values of the flow ---------------------------------------------------------------

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        Value::Number(n) => match n.as_f64() {
            // A float that is whole is written without its `.0`, as the service writes it.
            Some(f) if !n.is_i64() && !n.is_u64() => format!("{f}"),
            _ => n.to_string(),
        },
        Value::Bool(b) => b.to_string(),
        other => other.to_string(),
    }
}

fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

// The two functions below write a number as `eda_runtime::logic` does (`templates/runtime/logic.rs`); a test keeps
// them in step.
fn separators(language: &str) -> (&'static str, char) {
    let tag = language.trim().to_ascii_lowercase();
    if matches!(
        tag.as_str(),
        "de-ch" | "de_ch" | "fr-ch" | "fr_ch" | "it-ch" | "it_ch"
    ) {
        return ("\u{2019}", '.');
    }
    match tag.get(..2).unwrap_or(&tag) {
        "fr" | "pl" | "cs" | "sv" | "nb" | "fi" | "ru" | "uk" => ("\u{a0}", ','),
        "de" | "es" | "it" | "nl" | "pt" | "da" | "tr" | "id" | "el" | "ro" => (".", ','),
        _ => (",", '.'),
    }
}

fn grouped(digits: &str, separator: &str) -> String {
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push_str(separator);
        }
        out.push(c);
    }
    out
}

fn format_number(value: f64, decimals: i64, language: &str) -> String {
    if !value.is_finite() {
        return value.to_string();
    }
    let decimals = decimals.clamp(0, 6) as usize;
    let (group, point) = separators(language);
    let written = format!("{:.*}", decimals, value.abs());
    let (whole, fraction) = written.split_once('.').unwrap_or((&written, ""));
    let zero = written.chars().all(|c| c == '0' || c == '.');
    let mut out = String::new();
    if value < 0.0 && !zero {
        out.push('-');
    }
    out.push_str(&grouped(whole, group));
    if !fraction.is_empty() {
        out.push(point);
        out.push_str(fraction);
    }
    out
}

fn format_cents(cents: i64, language: &str) -> String {
    let (group, point) = separators(language);
    let all = cents.unsigned_abs();
    format!(
        "{}{}{point}{:02}",
        if cents < 0 { "-" } else { "" },
        grouped(&(all / 100).to_string(), group),
        all % 100
    )
}

struct Player<'a> {
    project: &'a Project,
    /// The variables of the flow and their types, for the ones the example data does not hold.
    vars: Vec<Var>,
    /// The values known so far, innermost last.
    env: Vec<(String, Value)>,
    doc_id: &'a str,
    doc_name: String,
    document: Option<Document>,
    margin: f32,
    blocks: Vec<Block>,
    images: Vec<Option<Vec<u8>>>,
    notes: Vec<String>,
}

impl Player<'_> {
    fn path(&self, path: &str) -> Value {
        let mut parts = path.split('.');
        let root = parts.next().unwrap_or_default();
        if let Some((_, value)) = self.env.iter().rev().find(|(n, _)| n == root) {
            let mut at = value;
            let mut found = true;
            for part in parts {
                match at.get(part) {
                    Some(next) => at = next,
                    None => {
                        found = false;
                        break;
                    }
                }
            }
            if found {
                return at.clone();
            }
        }
        let name = path.rsplit('.').next().unwrap_or(path);
        match self.vars.iter().find(|v| v.path == path) {
            Some(v) => label_sample(self.project, &v.ty, name),
            None => json!(format!("‹{path}›")),
        }
    }

    fn eval(&self, e: &Expr) -> Value {
        match e {
            Expr::Path { path } if path.is_empty() => json!(""),
            Expr::Path { path } => self.path(path),
            Expr::Literal { value } => value.clone(),
            Expr::Raw { .. } => json!("‹Rust›"),
            Expr::Now => json!("2026-01-15T10:30:00Z"),
            Expr::Template { template } => match parse_template(template) {
                Ok(parts) => json!(
                    parts
                        .iter()
                        .map(|p| match p {
                            TemplatePart::Text(t) => t.clone(),
                            TemplatePart::Path(path) => text(&self.path(path)),
                        })
                        .collect::<String>()
                ),
                Err(_) => json!(template),
            },
            Expr::Object { fields, .. } => Value::Object(
                fields
                    .iter()
                    .map(|a| (a.field.clone(), self.eval(&a.value)))
                    .collect(),
            ),
            Expr::Call { func, args } => self.call(*func, args),
        }
    }

    fn call(&self, func: Func, args: &[Expr]) -> Value {
        let v: Vec<Value> = args.iter().map(|a| self.eval(a)).collect();
        let s = |i: usize| v.get(i).map(text).unwrap_or_default();
        let f = |i: usize| v.get(i).and_then(number);
        let int = |i: usize| v.get(i).and_then(Value::as_i64);
        let unknown = || {
            let name = serde_json::to_value(func)
                .ok()
                .and_then(|n| n.as_str().map(String::from))
                .unwrap_or_default();
            json!(format!("‹{name}›"))
        };
        let arith = |whole: fn(i64, i64) -> Option<i64>, real: fn(f64, f64) -> f64| match (
            int(0),
            int(1),
        ) {
            (Some(a), Some(b)) => whole(a, b).map_or_else(unknown, |n| json!(n)),
            _ => match (f(0), f(1)) {
                (Some(a), Some(b)) => json!(real(a, b)),
                _ => unknown(),
            },
        };
        match func {
            Func::Concat => json!(v.iter().map(text).collect::<String>()),
            Func::Lower => json!(s(0).to_lowercase()),
            Func::Upper => json!(s(0).to_uppercase()),
            Func::Trim => json!(s(0).trim()),
            Func::Length => json!(s(0).chars().count()),
            Func::Replace => json!(s(0).replace(&s(1), &s(2))),
            Func::Add => arith(i64::checked_add, |a, b| a + b),
            Func::Sub => arith(i64::checked_sub, |a, b| a - b),
            Func::Mul => arith(i64::checked_mul, |a, b| a * b),
            Func::Div => arith(i64::checked_div, |a, b| a / b),
            Func::Rem => arith(i64::checked_rem, |a, b| a % b),
            Func::Min => arith(|a, b| Some(a.min(b)), f64::min),
            Func::Max => arith(|a, b| Some(a.max(b)), f64::max),
            Func::Round => f(0).map_or_else(unknown, |x| json!(x.round())),
            Func::Floor => f(0).map_or_else(unknown, |x| json!(x.floor())),
            Func::Ceil => f(0).map_or_else(unknown, |x| json!(x.ceil())),
            Func::ToInt32 | Func::ToInt64 | Func::ParseInt64 => {
                f(0).map_or_else(unknown, |x| json!(x as i64))
            }
            Func::ToDouble | Func::ParseDouble => f(0).map_or_else(unknown, |x| json!(x)),
            Func::ToText => json!(s(0)),
            Func::Default => match v.first() {
                Some(Value::Null) | None => v.get(1).cloned().unwrap_or(Value::Null),
                Some(a) => a.clone(),
            },
            Func::ListLength => json!(v.first().and_then(Value::as_array).map_or(0, Vec::len)),
            Func::At => match (v.first().and_then(Value::as_array), int(1)) {
                (Some(list), Some(i)) => usize::try_from(i)
                    .ok()
                    .and_then(|i| list.get(i).cloned())
                    .unwrap_or(Value::Null),
                _ => unknown(),
            },
            Func::PadLeft => {
                let (text, pad) = (s(0), s(2));
                let missing = usize::try_from(int(1).unwrap_or(0))
                    .unwrap_or(0)
                    .min(10_000)
                    .saturating_sub(text.chars().count());
                let before: String = pad.chars().take(1).cycle().take(missing).collect();
                json!(format!("{before}{text}"))
            }
            Func::FormatNumber => match f(0) {
                Some(x) => json!(format_number(x, int(1).unwrap_or(2), &s(2))),
                None => unknown(),
            },
            Func::FormatCents => match f(0) {
                Some(x) => json!(format_cents(x as i64, &s(1))),
                None => unknown(),
            },
            _ => unknown(),
        }
    }

    /// Whether these steps add to the document, at any depth.
    fn adds(&self, steps: &[Step]) -> bool {
        let mut found = false;
        for step in steps {
            step.walk(&mut |s| {
                found |= s.id() == self.doc_id
                    || (self.document.is_some() && s.pdf_doc() == Some(self.doc_name.as_str()));
            });
        }
        found
    }

    fn play(&mut self, steps: &[Step]) {
        for step in steps {
            match step {
                Step::Let { name, value, .. } => {
                    let value = self.eval(value);
                    self.env.push((name.clone(), value));
                }
                Step::Assign { name, value, .. } => {
                    let value = self.eval(value);
                    match self.env.iter_mut().rev().find(|(n, _)| n == name) {
                        Some(slot) => slot.1 = value,
                        None => self.env.push((name.clone(), value)),
                    }
                }
                Step::Branch {
                    then, otherwise, ..
                } => {
                    let side = if !self.adds(then) && self.adds(otherwise) {
                        otherwise
                    } else {
                        then
                    };
                    let mark = self.env.len();
                    self.play(side);
                    self.env.truncate(mark);
                }
                Step::ForEach {
                    item, list, steps, ..
                } => {
                    let elements = match self.eval(list) {
                        Value::Array(a) => a,
                        _ => vec![json!(format!("‹{item}›"))],
                    };
                    for element in elements.into_iter().take(MAX_TURNS) {
                        let mark = self.env.len();
                        self.env.push((item.clone(), element));
                        self.play(steps);
                        self.env.truncate(mark);
                    }
                }
                Step::PdfDocument {
                    id,
                    bind,
                    format,
                    landscape,
                    margin_mm,
                    title,
                    footer,
                    page_numbers,
                    ..
                } if id == self.doc_id => {
                    let value = |e: &Option<Expr>| {
                        e.as_ref().map(|e| text(&self.eval(e))).unwrap_or_default()
                    };
                    let document = Document::new(
                        match format {
                            PdfFormat::A4 => Format::A4,
                            PdfFormat::A5 => Format::A5,
                            PdfFormat::Letter => Format::Letter,
                        },
                        *landscape,
                        *margin_mm,
                        &value(title),
                        &value(footer),
                        *page_numbers,
                    );
                    self.margin = document.body().0;
                    self.doc_name = bind.clone();
                    self.document = Some(document);
                }
                _ if self.document.is_some() && step.pdf_doc() == Some(self.doc_name.as_str()) => {
                    self.block(step);
                }
                _ => {}
            }
        }
    }

    /// One block added to the document, and where it landed.
    fn block(&mut self, step: &Step) {
        let Some(mut doc) = self.document.take() else {
            return;
        };
        let before = doc.cursor();
        if let Err(e) = self.add(&mut doc, step) {
            self.notes.push(e);
        }
        let after = doc.cursor();
        let (body_top, body_bottom) = doc.body();
        let mut regions = vec![];
        for page in before.0..=after.0 {
            let top = if page == before.0 { before.1 } else { body_top };
            let bottom = if page == after.0 {
                after.1
            } else {
                body_bottom
            };
            if bottom > top + 0.5 {
                regions.push(Region { page, top, bottom });
            }
        }
        match self.blocks.iter_mut().find(|b| b.id == step.id()) {
            Some(b) => b.regions.extend(regions),
            None => self.blocks.push(Block {
                id: step.id().to_string(),
                regions,
            }),
        }
        self.document = Some(doc);
    }

    fn add(&mut self, doc: &mut Document, step: &Step) -> Result<(), String> {
        let align = |a: &PdfAlign| match a {
            PdfAlign::Left => Align::Left,
            PdfAlign::Center => Align::Center,
            PdfAlign::Right => Align::Right,
        };
        match step {
            Step::PdfText {
                text: value,
                size,
                bold,
                italic,
                align: a,
                color,
                ..
            } => doc.text(
                &text(&self.eval(value)),
                Style {
                    size: *size as f32,
                    bold: *bold,
                    italic: *italic,
                    align: align(a),
                    color: color.as_deref(),
                },
            ),
            Step::PdfColumns {
                left,
                right,
                right_align,
                size,
                bold,
                ..
            } => doc.columns(
                &text(&self.eval(left)),
                &text(&self.eval(right)),
                align(right_align),
                *size as f32,
                *bold,
            ),
            Step::PdfTable {
                rows,
                item,
                columns,
                size,
                ..
            } => {
                let elements = match self.eval(rows) {
                    Value::Array(a) => a,
                    _ => vec![],
                };
                let mut cells: Vec<Vec<String>> = vec![];
                for element in elements.into_iter().take(MAX_TURNS) {
                    self.env.push((item.clone(), element));
                    cells.push(columns.iter().map(|c| text(&self.eval(&c.value))).collect());
                    self.env.pop();
                }
                let columns: Vec<Column> = columns
                    .iter()
                    .map(|c| Column {
                        header: &c.header,
                        weight: c.weight,
                        align: align(&c.align),
                    })
                    .collect();
                doc.table(&columns, &cells, *size as f32)
            }
            Step::PdfFields {
                lines,
                align: a,
                width_mm,
                bold_last,
                size,
                ..
            } => {
                let rows: Vec<(&str, String)> = lines
                    .iter()
                    .map(|l| (l.field.as_str(), text(&self.eval(&l.value))))
                    .collect();
                doc.fields(&rows, align(a), *width_mm, *bold_last, *size as f32)
            }
            Step::PdfImage {
                image,
                width_mm,
                align: a,
                ..
            } => {
                let data = text(&self.eval(image));
                let count = doc
                    .shapes()
                    .iter()
                    .flatten()
                    .filter(|s| matches!(s, Shape::Image { .. }))
                    .count();
                let real = doc.image(&data, *width_mm, align(a)).is_ok();
                let result = if real {
                    Ok(())
                } else {
                    doc.image(PLACEHOLDER, *width_mm, align(a))
                };
                let drawn = doc
                    .shapes()
                    .iter()
                    .flatten()
                    .filter(|s| matches!(s, Shape::Image { .. }))
                    .count();
                if drawn > count {
                    self.images
                        .push(real.then(|| STANDARD.decode(data.trim()).unwrap_or_default()));
                }
                result
            }
            Step::PdfSeparator {
                kind, height_mm, ..
            } => match kind {
                PdfSeparatorKind::Space => doc.space(*height_mm),
                PdfSeparatorKind::Line => doc.rule(*height_mm),
                PdfSeparatorKind::PageBreak => doc.page_break(),
            },
            _ => Ok(()),
        }
        .map_err(|e| e.to_string())
    }
}

/// The document the step `doc_id` (a `pdfDocument`) starts in `steps`, played with `input` as the value of `input`.
/// `initial` is the schema of `input`. None when the step is not there.
pub fn build(
    project: &Project,
    initial: Option<&str>,
    steps: &[Step],
    doc_id: &str,
    input: &Value,
) -> Option<Preview> {
    // Every step of the flow, flat: the types of what they bind, for the values the example does not hold.
    let mut flat = vec![];
    for step in steps {
        step.walk(&mut |s| {
            if !matches!(s, Step::Branch { .. } | Step::ForEach { .. }) {
                flat.push(s.clone());
            }
        });
    }
    let mut player = Player {
        project,
        vars: variables(project, initial, &flat),
        env: vec![("input".into(), input.clone())],
        doc_id,
        doc_name: String::new(),
        document: None,
        margin: 0.0,
        blocks: vec![],
        images: vec![],
        notes: vec![],
    };
    player.play(steps);
    let document = player.document.take()?;
    let (width, height) = document.page_size();
    Some(Preview {
        width,
        height,
        margin: player.margin,
        pages: document.shapes(),
        blocks: player.blocks,
        images: player.images,
        notes: player.notes,
        document,
    })
}

#[cfg(test)]
mod tests {
    use sb_codegen::runtime_pdf::decode;

    use super::*;

    fn invoice() -> (Project, usize) {
        let mut p = sb_model::sample::orders();
        sb_model::sample::add_invoice_pdf(&mut p);
        let ri = p.services[0]
            .routes
            .iter()
            .position(|r| r.name == "invoice_pdf")
            .unwrap();
        (p, ri)
    }

    fn texts(preview: &Preview) -> Vec<String> {
        preview
            .pages
            .iter()
            .flatten()
            .filter_map(|s| match s {
                Shape::Text { line, .. } => Some(decode(line)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_sample_invoice_is_previewed_with_example_data_and_with_the_data_given() {
        let (p, ri) = invoice();
        let route = &p.services[0].routes[ri];
        let input = sample_input(&p, &route.request);
        assert_eq!(input["lines"].as_array().unwrap().len(), 3);
        let preview = build(&p, Some(&route.request), &route.steps, "pd1", &input).unwrap();
        assert_eq!(preview.pages.len(), 1);
        assert!(preview.notes.is_empty(), "{:?}", preview.notes);
        let all = texts(&preview);
        // A text of the example, a cell computed by an operation, the header of the table.
        assert!(all.iter().any(|t| t == "FACTURE"), "{all:?}");
        assert!(all.iter().any(|t| t.contains("‹number›")), "{all:?}");
        assert!(all.iter().any(|t| t == "125,00\u{a0}€"), "{all:?}");
        assert!(all.iter().any(|t| t == "Désignation"), "{all:?}");
        // The logo is not in the example: a grey box stands for it.
        assert_eq!(preview.images, [None]);
        // Every block that draws has its place on the page, in the order of the flow.
        let table = preview.blocks.iter().find(|b| b.id == "pd10").unwrap();
        assert_eq!(table.regions.len(), 1);
        assert!(table.regions[0].bottom > table.regions[0].top);
        let tops: Vec<f32> = preview
            .blocks
            .iter()
            .filter_map(|b| b.regions.first().map(|r| r.top))
            .collect();
        assert!(tops.windows(2).all(|w| w[0] <= w[1]), "{tops:?}");
        // The file is the one the service would write.
        assert!(preview.bytes().unwrap().starts_with(b"%PDF-1."));

        // The data of the author: their own lines, enough of them for a second page.
        let mut mine = input.clone();
        mine["number"] = json!("F-2026-0042");
        mine["lines"] = Value::Array(
            (0..80)
                .map(|i| json!({ "label": format!("Article {i}"), "quantity": 1, "unit_cents": 990, "total_cents": 990 }))
                .collect(),
        );
        let preview = build(&p, Some(&route.request), &route.steps, "pd1", &mine).unwrap();
        assert!(preview.pages.len() > 1);
        let all = texts(&preview);
        assert!(all.iter().any(|t| t.contains("F-2026-0042")), "{all:?}");
        assert!(all.iter().any(|t| t == "Article 79"));
        let table = preview.blocks.iter().find(|b| b.id == "pd10").unwrap();
        assert!(table.regions.len() > 1, "the table goes over several pages");
        // On a page it does not end on, it stops above the foot of the page.
        assert!(table.regions[0].bottom < preview.height - preview.margin - 8.0);
    }

    #[test]
    fn a_document_that_is_not_in_the_flow_has_no_preview() {
        let (p, ri) = invoice();
        let route = &p.services[0].routes[ri];
        assert!(build(&p, Some(&route.request), &route.steps, "nope", &json!({})).is_none());
        // Without data, the values come from the types of the flow.
        let preview = build(&p, Some(&route.request), &route.steps, "pd1", &json!({})).unwrap();
        assert!(texts(&preview).iter().any(|t| t.contains("‹number›")));
    }

    #[test]
    fn numbers_are_written_as_the_generated_service_writes_them() {
        assert_eq!(format_cents(123_450, "fr"), "1\u{a0}234,50");
        assert_eq!(format_cents(-5, "en"), "-0.05");
        assert_eq!(format_number(1234.5, 2, "de"), "1.234,50");
        assert_eq!(format_number(-0.001, 2, "fr"), "0,00");
        assert_eq!(
            format_number(1_234_567.0, 0, "fr-CH"),
            "1\u{2019}234\u{2019}567"
        );
        // The source the service runs holds the same rules.
        let logic = include_str!("../../sb-codegen/templates/runtime/logic.rs");
        for rule in [
            r#""fr" | "pl" | "cs" | "sv" | "nb" | "fi" | "ru" | "uk" => ("\u{a0}", ',')"#,
            r#""de" | "es" | "it" | "nl" | "pt" | "da" | "tr" | "id" | "el" | "ro" => (".", ',')"#,
        ] {
            assert!(logic.contains(rule), "{rule}");
        }
    }
}
