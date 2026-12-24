//! The fields of a step that shape a query or a refusal, edited with widgets like the rest (`stepjson`): the values
//! the database computes (`computed`, `groupBy`, `measures`), the numbers and the lists read from other tables
//! (`aggregates`, `children`), the circuit breaker of a call, what a refusing check publishes and answers, the answer
//! to a token of another issuer. With them a step is set whole from the window: nothing is left to the project file.
//! Every editor returns the new text of the field when the user changed something, as those of `stepjson` do.

use eframe::egui::{self, Frame, Margin, RichText, Stroke, Ui};
use sb_app::scope::Var;
use sb_model::{
    CircuitConfig, CmpOp, Expr, FailAs, FailPublish, OnFail, OtherIssuer, PdfAlign, PdfColumn,
    SqlAggFunc, SqlAggregate, SqlArith, SqlBucket, SqlCase, SqlChild, SqlComputed, SqlCondition,
    SqlExpr, SqlJoin, SqlJoinOn, SqlMeasure, SqlSort, Table, UsagePeriod,
};
use serde_json::{Value, json};

use super::assignments::{assignments, expr_editor, pick, sql_expr_editor};
use super::common::{commit_entry, icon_btn, link};
use super::stepjson::{
    OPS, PDF_ALIGNS, Query, STATUSES, column_as, columns_ticks, conditions, fill, joins, parse,
    push, small, status_words, then_by,
};
use crate::app::App;
use crate::theme::*;
use crate::widgets;

// ---- small parts ----

/// What is inside another value: a little to the right, under a word that says what it is.
fn nested<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            if !label.is_empty() {
                small(ui, label);
            }
            add(ui)
        })
        .inner
    })
    .inner
}

/// One element of a list, in its own frame.
fn boxed<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(PANEL2)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(10)
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;
            add(ui)
        })
        .inner
}

/// A text of a given width on a line (`0`: what is left, less `reserve`).
fn entry(
    ui: &mut Ui,
    id: egui::Id,
    value: &str,
    w: f32,
    reserve: f32,
    hint: &str,
) -> Option<String> {
    let w = if w > 0.0 {
        w
    } else {
        (ui.available_width() - reserve).max(60.0)
    };
    ui.allocate_ui_with_layout(
        egui::vec2(w, 30.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_width(w);
            commit_entry(ui, id, value, true, hint, true)
        },
    )
    .inner
}

/// A whole number after its label.
fn number(ui: &mut Ui, id: egui::Id, label: &str, value: u32) -> Option<u32> {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        small(ui, label);
        entry(ui, id, &value.to_string(), 90.0, 0.0, "")
            .and_then(|v| v.trim().parse::<u32>().ok())
            .filter(|n| *n != value)
    })
    .inner
}

/// The status, the message and the machine code of an answer.
fn refusal(
    ui: &mut Ui,
    id: egui::Id,
    status: u16,
    message: &str,
    code: Option<&str>,
) -> Option<(u16, String, Option<String>)> {
    let mut out = None;
    let keep = || (status, message.to_string(), code.map(String::from));
    let words = status_words();
    let now = STATUSES
        .iter()
        .find(|(c, _)| *c == status)
        .map_or(status.to_string(), |(c, w)| format!("{c} · {w}"));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if let Some(v) = pick(ui, id.with("status"), &now, &words, 170.0) {
            let status = v
                .split(' ')
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(400);
            out = Some((status, keep().1, keep().2));
        }
        if let Some(v) = commit_entry(
            ui,
            id.with("message"),
            message,
            false,
            "ce que le client reçoit",
            true,
        ) {
            out = Some((status, v, keep().2));
        }
    });
    let now = code.unwrap_or_default();
    if let Some(v) = commit_entry(
        ui,
        id.with("code"),
        now,
        true,
        "code d’erreur, ex. MDP_CHANGEMENT_REQUIS (facultatif)",
        true,
    ) {
        let v = v.trim().to_string();
        out = Some((status, keep().1, (!v.is_empty()).then_some(v)));
    }
    if let Some(why) = sb_model::error_code_problem(now).filter(|_| !now.is_empty()) {
        ui.label(
            RichText::new(format!("E_ERROR_CODE : {why}"))
                .size(11.0)
                .color(ERR),
        );
    }
    out
}

// ---- the circuit breaker of a call ----

/// A box to tick, then the three numbers. Returns `""` when it is turned off.
pub fn circuit(ui: &mut Ui, id: egui::Id, text: &str) -> Option<String> {
    let current: Option<CircuitConfig> = serde_json::from_str(text).ok();
    if let Some(on) = widgets::check(
        ui,
        current.is_some(),
        "Disjoncteur : ne plus appeler une dépendance qui va mal",
    ) {
        return Some(if on {
            // The defaults of the model.
            serde_json::from_str::<CircuitConfig>("{}")
                .map(|c| push(&c))
                .unwrap_or_default()
        } else {
            String::new()
        });
    }
    let c = current?;
    let mut next = c;
    if let Some(n) = number(
        ui,
        id.with("failures"),
        "Échecs qui ouvrent le circuit",
        c.failures,
    ) {
        next.failures = n;
    }
    if let Some(n) = number(
        ui,
        id.with("window"),
        "Comptés sur (secondes)",
        c.window_secs,
    ) {
        next.window_secs = n;
    }
    if let Some(n) = number(
        ui,
        id.with("open"),
        "Circuit ouvert pendant (secondes)",
        c.open_secs,
    ) {
        next.open_secs = n;
    }
    (next != c).then(|| push(&next))
}

// ---- the period of a quota ----

const PERIODS: [(&str, UsagePeriod); 5] = [
    ("par heure", UsagePeriod::Hour),
    ("par jour", UsagePeriod::Day),
    ("par mois", UsagePeriod::Month),
    ("par an", UsagePeriod::Year),
    ("depuis toujours", UsagePeriod::Forever),
];

pub fn period(ui: &mut Ui, id: egui::Id, text: &str) -> Option<String> {
    let now: UsagePeriod = serde_json::from_str(text).unwrap_or_default();
    let words: Vec<String> = PERIODS.iter().map(|(w, _)| (*w).to_string()).collect();
    let shown = PERIODS
        .iter()
        .find(|(_, p)| *p == now)
        .map_or("", |(w, _)| *w);
    let w = ui.available_width();
    pick(ui, id.with("period"), shown, &words, w)
        .and_then(|v| PERIODS.iter().find(|(w, _)| *w == v).map(|(_, p)| push(p)))
}

// ---- a list of values ----

/// The texts a password is compared with, and the like: one value per line.
pub fn values(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    text: &str,
    vars: &[Var],
    add: &str,
) -> Option<String> {
    let mut list = parse::<Vec<Expr>>(text);
    let mut changed = false;
    let mut remove = None;
    for (i, value) in list.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            fill(ui, 32.0, |ui| {
                if let Some(Some(e)) =
                    expr_editor(app, ui, (id, "value", i), None, false, Some(&*value), vars)
                {
                    *value = e;
                    changed = true;
                }
            });
            if icon_btn(ui, "trash", "Retirer", true).clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        list.remove(i);
        changed = true;
    }
    if link(ui, add).clicked() {
        list.push(Expr::Path {
            path: String::new(),
        });
        changed = true;
    }
    changed.then(|| push(&list))
}

// ---- the columns of a PDF table ----

/// What a column value can read besides the variables of the flow: the element of the list the rows come from, under
/// the name the step gives it, with its fields when it is a schema.
fn with_row_item(app: &App, vars: &[Var], step: &Value) -> Vec<Var> {
    let mut out = vars.to_vec();
    let item = step["item"].as_str().unwrap_or_default();
    if item.is_empty() {
        return out;
    }
    let element = match step["rows"]["kind"].as_str() {
        Some("path") => vars
            .iter()
            .find(|v| Some(v.path.as_str()) == step["rows"]["path"].as_str())
            .and_then(|v| v.ty.strip_prefix("liste de "))
            .map(str::to_string),
        // `split` and the like give texts.
        _ => Some("string".to_string()),
    };
    match element.as_deref() {
        Some(scalar @ ("string" | "bool" | "int32" | "int64" | "float" | "double" | "uuid")) => out
            .push(Var {
                path: item.to_string(),
                ty: scalar.to_string(),
            }),
        // A schema: its fields, as the scope lists those of `input`.
        Some(schema) => {
            for v in sb_app::scope::variables(&app.project(), Some(schema), &[]) {
                if let Some(rest) = v.path.strip_prefix("input") {
                    out.push(Var {
                        path: format!("{item}{rest}"),
                        ty: v.ty,
                    });
                }
            }
        }
        None => {}
    }
    out
}

/// The columns of a PDF table, one frame each: the title, the value of a cell, where it sits and the share of the
/// width the column takes.
pub fn pdf_columns(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    step: &Value,
    text: &str,
    vars: &[Var],
) -> Option<String> {
    let mut list = parse::<Vec<PdfColumn>>(text);
    let vars = with_row_item(app, vars, step);
    let mut changed = false;
    let mut remove = None;
    let mut swap = None;
    let count = list.len();
    for (i, column) in list.iter_mut().enumerate() {
        boxed(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let buttons = 32.0 + if count > 1 { 64.0 } else { 0.0 };
                if let Some(v) = entry(
                    ui,
                    id.with(("header", i)),
                    &column.header,
                    0.0,
                    buttons,
                    "titre de la colonne",
                ) {
                    column.header = v;
                    changed = true;
                }
                if count > 1 {
                    if icon_btn(ui, "up", "Vers la gauche du tableau", false).clicked() && i > 0 {
                        swap = Some((i, i - 1));
                    }
                    if icon_btn(ui, "down", "Vers la droite du tableau", false).clicked()
                        && i + 1 < count
                    {
                        swap = Some((i, i + 1));
                    }
                }
                if icon_btn(ui, "trash", "Retirer la colonne", true).clicked() {
                    remove = Some(i);
                }
            });
            nested(ui, "Valeur d’une cellule", |ui| {
                if let Some(Some(e)) = expr_editor(
                    app,
                    ui,
                    (id, "value", i),
                    None,
                    false,
                    Some(&column.value),
                    &vars,
                ) {
                    column.value = e;
                    changed = true;
                }
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                small(ui, "Alignement");
                let words: Vec<String> = PDF_ALIGNS.iter().map(|(_, l)| (*l).to_string()).collect();
                let word = serde_json::to_value(column.align).unwrap_or_default();
                let now = PDF_ALIGNS
                    .iter()
                    .find(|(w, _)| Some(*w) == word.as_str())
                    .map_or("", |(_, l)| *l);
                if let Some(v) = pick(ui, id.with(("align", i)), now, &words, 120.0)
                    && let Some((w, _)) = PDF_ALIGNS.iter().find(|(_, l)| *l == v)
                    && let Ok(align) = serde_json::from_value::<PdfAlign>(json!(w))
                {
                    column.align = align;
                    changed = true;
                }
                if let Some(v) = number(
                    ui,
                    id.with(("weight", i)),
                    "Part de la largeur",
                    column.weight,
                ) {
                    column.weight = v;
                    changed = true;
                }
            });
        });
    }
    if let Some((a, b)) = swap {
        list.swap(a, b);
        changed = true;
    }
    if let Some(i) = remove {
        list.remove(i);
        changed = true;
    }
    if link(ui, "+ Ajouter une colonne").clicked() {
        list.push(PdfColumn {
            header: String::new(),
            value: Expr::Path {
                path: String::new(),
            },
            align: PdfAlign::Left,
            weight: 1,
        });
        changed = true;
    }
    changed.then(|| push(&list))
}

// ---- what a refusing check publishes and answers ----

/// The event of a refusal, behind a box: the new one when it changed (`Some(None)`: the box is no longer ticked).
fn event(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    service: usize,
    current: &Option<FailPublish>,
    label: &str,
    vars: &[Var],
) -> Option<Option<FailPublish>> {
    let mut next = None;
    let project = app.project();
    // The topics this service may publish on, else all of them.
    let sname = project
        .services
        .get(service)
        .map(|s| s.name.clone())
        .unwrap_or_default();
    let mut topics: Vec<String> = project
        .topics
        .iter()
        .filter(|t| t.producers.contains(&sname))
        .map(|t| t.name.clone())
        .collect();
    if topics.is_empty() {
        topics = project.topics.iter().map(|t| t.name.clone()).collect();
    }

    if let Some(on) = widgets::check(ui, current.is_some(), label) {
        next = Some(on.then(|| FailPublish {
            topic: topics.first().cloned().unwrap_or_default(),
            payload: vec![],
        }));
    }
    if let Some(p) = current {
        nested(ui, "", |ui| {
            let w = ui.available_width();
            if let Some(v) = pick(ui, id.with("topic"), &p.topic, &topics, w) {
                next = Some(Some(FailPublish {
                    topic: v,
                    payload: vec![],
                }));
            }
            if let Some(topic) = project.topic(&p.topic) {
                small(ui, "Contenu de l’événement");
                if let Some(change) = assignments(
                    app,
                    ui,
                    id.with("payload"),
                    &topic.message,
                    &p.payload,
                    vars,
                ) {
                    let mut payload = p.payload.clone();
                    change(&mut payload);
                    next = Some(Some(FailPublish {
                        topic: p.topic.clone(),
                        payload,
                    }));
                }
            }
        });
    }
    next
}

/// The event a `fail` leaves behind. Returns `""` when the box is not ticked.
pub fn refusal_event(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    service: usize,
    text: &str,
    vars: &[Var],
) -> Option<String> {
    let current: Option<FailPublish> = serde_json::from_str(text).ok();
    let label = "Publier un événement, gardé malgré le refus";
    let next = event(app, ui, id, service, &current, label, vars)?;
    Some(next.map(|n| push(&n)).unwrap_or_default())
}

/// Two boxes: an event for the audit trail, and an answer of its own. Returns `""` when neither is ticked.
pub fn on_fail(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    service: usize,
    text: &str,
    vars: &[Var],
) -> Option<String> {
    let current: OnFail = serde_json::from_str(text).unwrap_or(OnFail {
        publish: None,
        fail: None,
    });
    let mut next = current.clone();
    if let Some(publish) = event(
        app,
        ui,
        id,
        service,
        &current.publish,
        "Publier un événement quand le contrôle refuse",
        vars,
    ) {
        next.publish = publish;
    }

    if let Some(on) = widgets::check(
        ui,
        current.fail.is_some(),
        "Répondre autre chose que la réponse du contrôle",
    ) {
        next.fail = on.then(|| FailAs {
            status: 401,
            message: "invalid credentials".into(),
            code: None,
        });
    }
    if let Some(f) = &current.fail {
        nested(ui, "", |ui| {
            if let Some((status, message, code)) =
                refusal(ui, id.with("fail"), f.status, &f.message, f.code.as_deref())
            {
                next.fail = Some(FailAs {
                    status,
                    message,
                    code,
                });
            }
        });
    }
    (next != current).then(|| {
        if next.publish.is_none() && next.fail.is_none() {
            String::new()
        } else {
            push(&next)
        }
    })
}

// ---- the token of another issuer ----

pub fn other_issuer(ui: &mut Ui, id: egui::Id, text: &str) -> Option<String> {
    let current: Option<OtherIssuer> = serde_json::from_str(text).ok();
    if let Some(on) = widgets::check(
        ui,
        current.is_some(),
        "Répondre à part à un jeton valide d’un autre émetteur",
    ) {
        return Some(if on {
            push(&OtherIssuer {
                issuer: "auth-restricted".into(),
                status: 403,
                message: "password change required".into(),
                code: None,
            })
        } else {
            String::new()
        });
    }
    let o = current?;
    let mut next = o.clone();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        small(ui, "Émetteur (iss)");
        if let Some(v) = commit_entry(
            ui,
            id.with("issuer"),
            &o.issuer,
            true,
            "auth-restricted",
            false,
        ) {
            next.issuer = v;
        }
    });
    if let Some((status, message, code)) = refusal(
        ui,
        id.with("answer"),
        o.status,
        &o.message,
        o.code.as_deref(),
    ) {
        next.status = status;
        next.message = message;
        next.code = code;
    }
    (next != o).then(|| push(&next))
}

// ---- a value the database computes ----

const SQL_KINDS: [&str; 11] = [
    "Colonne",
    "Valeur",
    "Calcul",
    "Comparaison",
    "Et",
    "Ou",
    "Non",
    "Est nul",
    "Selon le cas",
    "Premier non nul",
    "Période",
];

const ARITH: [(&str, SqlArith); 4] = [
    ("+", SqlArith::Add),
    ("−", SqlArith::Sub),
    ("×", SqlArith::Mul),
    ("÷", SqlArith::Div),
];

const BUCKETS: [(&str, SqlBucket); 3] = [
    ("jour", SqlBucket::Day),
    ("semaine", SqlBucket::Week),
    ("mois", SqlBucket::Month),
];

fn sql_kind(e: &SqlExpr) -> &'static str {
    match e {
        SqlExpr::Column { .. } => "Colonne",
        SqlExpr::Value { .. } => "Valeur",
        SqlExpr::Arith { .. } => "Calcul",
        SqlExpr::Compare { .. } => "Comparaison",
        SqlExpr::And { .. } => "Et",
        SqlExpr::Or { .. } => "Ou",
        SqlExpr::Not { .. } => "Non",
        SqlExpr::IsNull { .. } => "Est nul",
        SqlExpr::Case { .. } => "Selon le cas",
        SqlExpr::Coalesce { .. } => "Premier non nul",
        SqlExpr::Bucket { .. } => "Période",
    }
}

fn first_column(cols: &[String]) -> SqlExpr {
    SqlExpr::Column {
        column: cols.first().cloned().unwrap_or_default(),
    }
}

fn zero() -> SqlExpr {
    SqlExpr::Value {
        value: Expr::Literal {
            value: Value::from(0),
        },
    }
}

/// A value of another kind, made around the one there was: a column becomes the first number of a calculation.
fn of_kind(kind: &str, cols: &[String], was: &SqlExpr) -> SqlExpr {
    let was = || Box::new(was.clone());
    match kind {
        "Colonne" => first_column(cols),
        "Valeur" => zero(),
        "Calcul" => SqlExpr::Arith {
            op: SqlArith::Add,
            left: was(),
            right: Box::new(zero()),
        },
        "Comparaison" => SqlExpr::Compare {
            op: CmpOp::Eq,
            left: was(),
            right: Box::new(zero()),
        },
        "Et" => SqlExpr::And { all: vec![*was()] },
        "Ou" => SqlExpr::Or { any: vec![*was()] },
        "Non" => SqlExpr::Not { expr: was() },
        "Est nul" => SqlExpr::IsNull { expr: was() },
        "Selon le cas" => SqlExpr::Case {
            cases: vec![SqlCase {
                when: SqlExpr::Compare {
                    op: CmpOp::Gt,
                    left: Box::new(first_column(cols)),
                    right: Box::new(zero()),
                },
                then: *was(),
            }],
            otherwise: Box::new(zero()),
        },
        "Premier non nul" => SqlExpr::Coalesce {
            args: vec![*was(), zero()],
        },
        _ => SqlExpr::Bucket {
            expr: was(),
            unit: SqlBucket::Day,
            time_zone: "Europe/Paris".into(),
        },
    }
}

/// A list of values inside a value (`Et`, `Ou`, `Premier non nul`).
fn sql_list(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    cols: &[String],
    list: &[SqlExpr],
    vars: &[Var],
) -> Option<Vec<SqlExpr>> {
    let mut next = list.to_vec();
    let mut changed = false;
    let mut remove = None;
    for (i, e) in list.iter().enumerate() {
        nested(ui, "", |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let w = (ui.available_width() - 32.0).max(80.0);
                ui.allocate_ui(egui::vec2(w, 0.0), |ui| {
                    ui.set_width(w);
                    if let Some(v) = sql_expr(app, ui, id.with(i), cols, e, vars) {
                        next[i] = v;
                        changed = true;
                    }
                });
                if icon_btn(ui, "trash", "Retirer", true).clicked() {
                    remove = Some(i);
                }
            });
        });
    }
    if let Some(i) = remove {
        next.remove(i);
        changed = true;
    }
    if nested(ui, "", |ui| link(ui, "+ Ajouter").clicked()) {
        next.push(first_column(cols));
        changed = true;
    }
    changed.then_some(next)
}

/// A value the database computes, as a tree: its kind, what goes with it on the same line, then what it is made of.
/// `cols`: the columns it can read.
pub fn sql_expr(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    cols: &[String],
    e: &SqlExpr,
    vars: &[Var],
) -> Option<SqlExpr> {
    let mut out = None;
    let kinds: Vec<String> = SQL_KINDS.map(String::from).to_vec();
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if let Some(k) = pick(ui, id.with("kind"), sql_kind(e), &kinds, 130.0) {
                out = Some(of_kind(&k, cols, e));
            }
            match e {
                SqlExpr::Column { column } => {
                    let w = ui.available_width();
                    if let Some(v) = pick(ui, id.with("column"), column, cols, w) {
                        out = Some(SqlExpr::Column { column: v });
                    }
                }
                SqlExpr::Value { value } => {
                    let edited = fill(ui, 0.0, |ui| {
                        sql_expr_editor(
                            app,
                            ui,
                            (id, "value"),
                            None,
                            false,
                            Some(value),
                            vars,
                            true,
                        )
                    });
                    if let Some(Some(v)) = edited {
                        out = Some(SqlExpr::Value { value: v });
                    }
                }
                SqlExpr::Arith { op, left, right } => {
                    let words: Vec<String> = ARITH.iter().map(|(w, _)| (*w).to_string()).collect();
                    let now = ARITH.iter().find(|(_, o)| o == op).map_or("+", |(w, _)| *w);
                    if let Some(v) = pick(ui, id.with("op"), now, &words, 60.0)
                        && let Some((_, op)) = ARITH.iter().find(|(w, _)| *w == v)
                    {
                        out = Some(SqlExpr::Arith {
                            op: *op,
                            left: left.clone(),
                            right: right.clone(),
                        });
                    }
                }
                SqlExpr::Compare { op, left, right } => {
                    let words: Vec<String> = OPS.iter().map(|(w, _)| (*w).to_string()).collect();
                    let now = OPS.iter().find(|(_, o)| o == op).map_or("=", |(w, _)| *w);
                    if let Some(v) = pick(ui, id.with("op"), now, &words, 60.0)
                        && let Some((_, op)) = OPS.iter().find(|(w, _)| *w == v)
                    {
                        out = Some(SqlExpr::Compare {
                            op: *op,
                            left: left.clone(),
                            right: right.clone(),
                        });
                    }
                }
                SqlExpr::Bucket {
                    expr,
                    unit,
                    time_zone,
                } => {
                    let words: Vec<String> =
                        BUCKETS.iter().map(|(w, _)| (*w).to_string()).collect();
                    let now = BUCKETS
                        .iter()
                        .find(|(_, u)| u == unit)
                        .map_or("jour", |(w, _)| *w);
                    if let Some(v) = pick(ui, id.with("unit"), now, &words, 100.0)
                        && let Some((_, unit)) = BUCKETS.iter().find(|(w, _)| *w == v)
                    {
                        out = Some(SqlExpr::Bucket {
                            expr: expr.clone(),
                            unit: *unit,
                            time_zone: time_zone.clone(),
                        });
                    }
                    if let Some(v) = entry(ui, id.with("tz"), time_zone, 0.0, 0.0, "Europe/Paris") {
                        out = Some(SqlExpr::Bucket {
                            expr: expr.clone(),
                            unit: *unit,
                            time_zone: v.trim().to_string(),
                        });
                    }
                }
                _ => {}
            }
        });
        match e {
            SqlExpr::Arith { op, left, right } => {
                if let Some(v) = nested(ui, "Premier nombre", |ui| {
                    sql_expr(app, ui, id.with("left"), cols, left, vars)
                }) {
                    out = Some(SqlExpr::Arith {
                        op: *op,
                        left: Box::new(v),
                        right: right.clone(),
                    });
                }
                if let Some(v) = nested(ui, "Second nombre", |ui| {
                    sql_expr(app, ui, id.with("right"), cols, right, vars)
                }) {
                    out = Some(SqlExpr::Arith {
                        op: *op,
                        left: left.clone(),
                        right: Box::new(v),
                    });
                }
            }
            SqlExpr::Compare { op, left, right } => {
                if let Some(v) = nested(ui, "À gauche", |ui| {
                    sql_expr(app, ui, id.with("left"), cols, left, vars)
                }) {
                    out = Some(SqlExpr::Compare {
                        op: *op,
                        left: Box::new(v),
                        right: right.clone(),
                    });
                }
                if let Some(v) = nested(ui, "À droite", |ui| {
                    sql_expr(app, ui, id.with("right"), cols, right, vars)
                }) {
                    out = Some(SqlExpr::Compare {
                        op: *op,
                        left: left.clone(),
                        right: Box::new(v),
                    });
                }
            }
            SqlExpr::And { all } => {
                if let Some(v) = sql_list(app, ui, id.with("all"), cols, all, vars) {
                    out = Some(SqlExpr::And { all: v });
                }
            }
            SqlExpr::Or { any } => {
                if let Some(v) = sql_list(app, ui, id.with("any"), cols, any, vars) {
                    out = Some(SqlExpr::Or { any: v });
                }
            }
            SqlExpr::Coalesce { args } => {
                if let Some(v) = sql_list(app, ui, id.with("args"), cols, args, vars) {
                    out = Some(SqlExpr::Coalesce { args: v });
                }
            }
            SqlExpr::Not { expr } => {
                if let Some(v) = nested(ui, "", |ui| {
                    sql_expr(app, ui, id.with("expr"), cols, expr, vars)
                }) {
                    out = Some(SqlExpr::Not { expr: Box::new(v) });
                }
            }
            SqlExpr::IsNull { expr } => {
                if let Some(v) = nested(ui, "", |ui| {
                    sql_expr(app, ui, id.with("expr"), cols, expr, vars)
                }) {
                    out = Some(SqlExpr::IsNull { expr: Box::new(v) });
                }
            }
            SqlExpr::Bucket {
                expr,
                unit,
                time_zone,
            } => {
                if let Some(v) = nested(ui, "De la date", |ui| {
                    sql_expr(app, ui, id.with("expr"), cols, expr, vars)
                }) {
                    out = Some(SqlExpr::Bucket {
                        expr: Box::new(v),
                        unit: *unit,
                        time_zone: time_zone.clone(),
                    });
                }
            }
            SqlExpr::Case { cases, otherwise } => {
                let mut next = cases.clone();
                let mut changed = false;
                let mut remove = None;
                for (i, c) in cases.iter().enumerate() {
                    nested(ui, "", |ui| {
                        ui.horizontal(|ui| {
                            small(ui, &format!("Cas {} : si", i + 1));
                            if icon_btn(ui, "trash", "Retirer ce cas", true).clicked() {
                                remove = Some(i);
                            }
                        });
                        if let Some(v) =
                            sql_expr(app, ui, id.with(("when", i)), cols, &c.when, vars)
                        {
                            next[i].when = v;
                            changed = true;
                        }
                        small(ui, "alors");
                        if let Some(v) =
                            sql_expr(app, ui, id.with(("then", i)), cols, &c.then, vars)
                        {
                            next[i].then = v;
                            changed = true;
                        }
                    });
                }
                if let Some(i) = remove {
                    next.remove(i);
                    changed = true;
                }
                if nested(ui, "", |ui| link(ui, "+ Ajouter un cas").clicked()) {
                    next.push(SqlCase {
                        when: SqlExpr::Compare {
                            op: CmpOp::Gt,
                            left: Box::new(first_column(cols)),
                            right: Box::new(zero()),
                        },
                        then: zero(),
                    });
                    changed = true;
                }
                let mut other = otherwise.clone();
                if let Some(v) = nested(ui, "Sinon", |ui| {
                    sql_expr(app, ui, id.with("otherwise"), cols, otherwise, vars)
                }) {
                    other = Box::new(v);
                    changed = true;
                }
                if changed {
                    out = Some(SqlExpr::Case {
                        cases: next,
                        otherwise: other,
                    });
                }
            }
            SqlExpr::Column { .. } | SqlExpr::Value { .. } => {}
        }
    });
    out
}

/// A value that may be left out: a box to tick, then the value.
fn optional_sql(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    label: &str,
    cols: &[String],
    e: Option<&SqlExpr>,
    vars: &[Var],
) -> Option<Option<SqlExpr>> {
    if let Some(on) = widgets::check(ui, e.is_some(), label) {
        return Some(on.then(|| first_column(cols)));
    }
    let e = e?;
    nested(ui, "", |ui| sql_expr(app, ui, id, cols, e, vars)).map(Some)
}

/// The rows a step keeps: a boolean, a comparison to start with.
pub(super) fn filter(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    cols: &[String],
    text: &str,
    vars: &[Var],
) -> Option<String> {
    let now = parse::<Option<SqlExpr>>(text);
    let label = "Seulement les lignes où…";
    let next = optional_sql(app, ui, id, label, cols, now.as_ref(), vars)?;
    Some(match next {
        None => String::new(),
        Some(e @ SqlExpr::Column { .. }) if now.is_none() => {
            push(&of_kind("Comparaison", cols, &e))
        }
        Some(e) => push(&e),
    })
}

// ---- computed fields and group keys ----

/// `field = value computed by the database`, one per frame. `noun`: what a line is called on the add link.
pub fn computed(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    cols: &[String],
    text: &str,
    vars: &[Var],
    noun: &str,
) -> Option<String> {
    let list = parse::<Vec<SqlComputed>>(text);
    let mut next = list.clone();
    let mut changed = false;
    let mut remove = None;
    for (i, c) in list.iter().enumerate() {
        boxed(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if let Some(v) = entry(
                    ui,
                    id.with(("field", i)),
                    &c.field,
                    0.0,
                    32.0,
                    "champ du schéma (stock.disponible)",
                ) {
                    next[i].field = v.trim().to_string();
                    changed = true;
                }
                if icon_btn(ui, "trash", "Retirer", true).clicked() {
                    remove = Some(i);
                }
            });
            if let Some(v) = sql_expr(app, ui, id.with(("expr", i)), cols, &c.expr, vars) {
                next[i].expr = v;
                changed = true;
            }
        });
    }
    if let Some(i) = remove {
        next.remove(i);
        changed = true;
    }
    if link(ui, &format!("+ Ajouter {noun}")).clicked() {
        next.push(SqlComputed {
            field: String::new(),
            expr: first_column(cols),
        });
        changed = true;
    }
    changed.then(|| push(&next))
}

// ---- the measures of an aggregate ----

const FUNCS: [(&str, SqlAggFunc); 6] = [
    ("nombre", SqlAggFunc::Count),
    ("valeurs distinctes", SqlAggFunc::CountDistinct),
    ("somme", SqlAggFunc::Sum),
    ("minimum", SqlAggFunc::Min),
    ("maximum", SqlAggFunc::Max),
    ("moyenne", SqlAggFunc::Avg),
];

fn func_pick(ui: &mut Ui, id: egui::Id, now: SqlAggFunc) -> Option<SqlAggFunc> {
    let words: Vec<String> = FUNCS.iter().map(|(w, _)| (*w).to_string()).collect();
    let shown = FUNCS
        .iter()
        .find(|(_, f)| *f == now)
        .map_or("", |(w, _)| *w);
    pick(ui, id, shown, &words, 110.0)
        .and_then(|v| FUNCS.iter().find(|(w, _)| *w == v).map(|(_, f)| *f))
}

pub fn measures(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    cols: &[String],
    text: &str,
    vars: &[Var],
) -> Option<String> {
    let list = parse::<Vec<SqlMeasure>>(text);
    let mut next = list.clone();
    let mut changed = false;
    let mut remove = None;
    for (i, m) in list.iter().enumerate() {
        boxed(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if let Some(f) = func_pick(ui, id.with(("func", i)), m.func) {
                    next[i].func = f;
                    // Everything but a count is computed over a value.
                    if f != SqlAggFunc::Count && m.expr.is_none() {
                        next[i].expr = Some(first_column(cols));
                    }
                    changed = true;
                }
                if let Some(v) = entry(
                    ui,
                    id.with(("field", i)),
                    &m.field,
                    0.0,
                    32.0,
                    "champ du schéma",
                ) {
                    next[i].field = v.trim().to_string();
                    changed = true;
                }
                if icon_btn(ui, "trash", "Retirer", true).clicked() {
                    remove = Some(i);
                }
            });
            if let Some(v) = optional_sql(
                app,
                ui,
                id.with(("expr", i)),
                "Sur une valeur (obligatoire sauf pour un nombre)",
                cols,
                m.expr.as_ref(),
                vars,
            ) {
                next[i].expr = v;
                changed = true;
            }
            if let Some(v) = optional_sql(
                app,
                ui,
                id.with(("filter", i)),
                "Seulement les lignes où…",
                cols,
                m.filter.as_ref(),
                vars,
            ) {
                next[i].filter = v.map(|e| match e {
                    // A filter is a boolean: a bare column becomes a comparison to fill in.
                    SqlExpr::Column { .. } if m.filter.is_none() => {
                        of_kind("Comparaison", cols, &e)
                    }
                    e => e,
                });
                changed = true;
            }
        });
    }
    if let Some(i) = remove {
        next.remove(i);
        changed = true;
    }
    if link(ui, "+ Ajouter une mesure").clicked() {
        next.push(SqlMeasure {
            field: String::new(),
            func: SqlAggFunc::Count,
            expr: None,
            filter: None,
        });
        changed = true;
    }
    changed.then(|| push(&next))
}

// ---- numbers and lists read from another table ----

fn tables_of(app: &App, service: usize) -> Vec<Table> {
    app.project()
        .services
        .get(service)
        .map(|s| s.tables.clone())
        .unwrap_or_default()
}

fn bare_columns(table: Option<&Table>) -> Vec<String> {
    table
        .map(|t| t.columns.iter().map(|c| c.name.clone()).collect())
        .unwrap_or_default()
}

/// How the rows of another table point to the row: pairs `column of the query = column of the table`.
fn on_pairs(
    ui: &mut Ui,
    id: egui::Id,
    on: &[SqlJoinOn],
    parent: &[String],
    child: &[String],
) -> Option<Vec<SqlJoinOn>> {
    let mut next = on.to_vec();
    let mut changed = false;
    let mut remove = None;
    for (i, pair) in on.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let w = ((ui.available_width() - 60.0) / 2.0).max(80.0);
            if let Some(v) = pick(ui, id.with(("ref", i)), &pair.ref_column, child, w) {
                next[i].ref_column = v;
                changed = true;
            }
            ui.label(RichText::new("=").color(FAINT));
            if let Some(v) = pick(ui, id.with(("col", i)), &pair.column, parent, w) {
                next[i].column = v;
                changed = true;
            }
            if icon_btn(ui, "trash", "Retirer cette paire", true).clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        next.remove(i);
        changed = true;
    }
    if link(ui, "+ Ajouter une paire de colonnes").clicked() {
        next.push(SqlJoinOn {
            column: parent.first().cloned().unwrap_or_default(),
            ref_column: child.first().cloned().unwrap_or_default(),
        });
        changed = true;
    }
    changed.then_some(next)
}

/// The pair a foreign key of `table` towards the table of the query gives, else the first columns.
fn first_pair(q: &Query, table: &Table) -> Vec<SqlJoinOn> {
    let found = table.foreign_keys.iter().find(|fk| fk.ref_table == q.base);
    match found {
        Some(fk) => fk
            .columns
            .iter()
            .zip(&fk.ref_columns)
            .map(|(c, r)| SqlJoinOn {
                column: r.clone(),
                ref_column: c.clone(),
            })
            .collect(),
        None => vec![SqlJoinOn {
            column: q.choices().first().cloned().unwrap_or_default(),
            ref_column: table
                .columns
                .first()
                .map(|c| c.name.clone())
                .unwrap_or_default(),
        }],
    }
}

/// For each row, a number computed over the rows of another table that point to it.
pub(super) fn aggregates(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    service: usize,
    q: &Query,
    text: &str,
    vars: &[Var],
) -> Option<String> {
    let list = parse::<Vec<SqlAggregate>>(text);
    let mut next = list.clone();
    let mut changed = false;
    let mut remove = None;
    let all = tables_of(app, service);
    let names: Vec<String> = all.iter().map(|t| t.name.clone()).collect();
    let parent = q.choices();
    for (i, a) in list.iter().enumerate() {
        let table = all.iter().find(|t| t.name == a.table);
        let cols = bare_columns(table);
        boxed(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if let Some(f) = func_pick(ui, id.with(("func", i)), a.func) {
                    next[i].func = f;
                    if f != SqlAggFunc::Count && a.expr.is_none() {
                        next[i].expr = Some(first_column(&cols));
                    }
                    changed = true;
                }
                small(ui, "des lignes de");
                let w = (ui.available_width() - 32.0).max(80.0);
                if let Some(v) = pick(ui, id.with(("table", i)), &a.table, &names, w) {
                    if let Some(t) = all.iter().find(|t| t.name == v) {
                        next[i].on = first_pair(q, t);
                    }
                    next[i].table = v;
                    next[i].expr = None;
                    next[i].filter = None;
                    next[i].conditions = vec![];
                    changed = true;
                }
                if icon_btn(ui, "trash", "Retirer", true).clicked() {
                    remove = Some(i);
                }
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                small(ui, "dans le champ");
                if let Some(v) = entry(
                    ui,
                    id.with(("field", i)),
                    &a.field,
                    0.0,
                    0.0,
                    "champ du schéma (totaux.nb_lignes)",
                ) {
                    next[i].field = v.trim().to_string();
                    changed = true;
                }
            });
            small(
                ui,
                "Liées par : colonne de cette table = colonne de la requête",
            );
            if let Some(v) = on_pairs(ui, id.with(("on", i)), &a.on, &parent, &cols) {
                next[i].on = v;
                changed = true;
            }
            if let Some(v) = optional_sql(
                app,
                ui,
                id.with(("expr", i)),
                "Sur une valeur (obligatoire sauf pour un nombre)",
                &cols,
                a.expr.as_ref(),
                vars,
            ) {
                next[i].expr = v;
                changed = true;
            }
            if let Some(sub) = Query::for_table(app, service, &a.table, &[]) {
                small(ui, "Conditions sur ses lignes");
                if let Some(v) = conditions(
                    app,
                    ui,
                    id.with(("where", i)),
                    Some(&sub),
                    &push(&a.conditions),
                    vars,
                ) {
                    next[i].conditions = parse::<Vec<SqlCondition>>(&v);
                    changed = true;
                }
            }
            if let Some(v) = optional_sql(
                app,
                ui,
                id.with(("filter", i)),
                "Seulement les lignes où…",
                &cols,
                a.filter.as_ref(),
                vars,
            ) {
                next[i].filter = v.map(|e| match e {
                    SqlExpr::Column { .. } if a.filter.is_none() => {
                        of_kind("Comparaison", &cols, &e)
                    }
                    e => e,
                });
                changed = true;
            }
        });
    }
    if let Some(i) = remove {
        next.remove(i);
        changed = true;
    }
    if link(ui, "+ Ajouter un agrégat").clicked()
        && let Some(t) = all.iter().find(|t| t.name != q.base).or(all.first())
    {
        next.push(SqlAggregate {
            field: String::new(),
            func: SqlAggFunc::Count,
            table: t.name.clone(),
            on: first_pair(q, t),
            expr: None,
            conditions: vec![],
            filter: None,
        });
        changed = true;
    }
    changed.then(|| push(&next))
}

/// For each row, the rows of another table that point to it, as a list: each reads like a select of its own, with
/// lists of its own under it.
#[allow(clippy::too_many_arguments)]
pub(super) fn children(
    app: &mut App,
    ui: &mut Ui,
    id: egui::Id,
    service: usize,
    q: &Query,
    text: &str,
    vars: &[Var],
) -> Option<String> {
    let list = parse::<Vec<SqlChild>>(text);
    let mut next = list.clone();
    let mut changed = false;
    let mut remove = None;
    let all = tables_of(app, service);
    let names: Vec<String> = all.iter().map(|t| t.name.clone()).collect();
    let parent = q.choices();
    for (i, c) in list.iter().enumerate() {
        let table = all.iter().find(|t| t.name == c.table);
        let own = bare_columns(table);
        let id = id.with(("child", i));
        boxed(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                small(ui, "Lignes de");
                let w = ((ui.available_width() - 110.0) / 2.0).max(80.0);
                if let Some(v) = pick(ui, id.with("table"), &c.table, &names, w) {
                    // Another table: nothing of the old one holds.
                    let on = all
                        .iter()
                        .find(|t| t.name == v)
                        .map(|t| first_pair(q, t))
                        .unwrap_or_default();
                    next[i] = blank_child(&c.field, &v, on);
                    changed = true;
                }
                small(ui, "dans");
                if let Some(v) = entry(
                    ui,
                    id.with("field"),
                    &c.field,
                    0.0,
                    32.0,
                    "champ liste du schéma",
                ) {
                    next[i].field = v.trim().to_string();
                    changed = true;
                }
                if icon_btn(ui, "trash", "Retirer cette sous-liste", true).clicked() {
                    remove = Some(i);
                }
            });
            small(ui, "Liées par : colonne de cette table = colonne du parent");
            if let Some(v) = on_pairs(ui, id.with("on"), &c.on, &parent, &own) {
                next[i].on = v;
                changed = true;
            }
            let Some(sub) = Query::for_table(app, service, &c.table, &c.joins) else {
                small(ui, "Choisissez une table du service.");
                return;
            };
            let cols = sub.choices();
            small(ui, "Colonnes lues");
            if let Some(v) = columns_ticks(ui, &sub, &c.columns.join(", ")) {
                next[i].columns = v
                    .split(',')
                    .map(|x| x.trim().to_string())
                    .filter(|x| !x.is_empty())
                    .collect();
                changed = true;
            }
            if !c.columns.is_empty() {
                small(ui, "Noms des champs");
                if let Some(v) = column_as(
                    ui,
                    id,
                    &json!({ "columns": c.columns }),
                    &push(&c.column_as),
                ) {
                    next[i].column_as = parse(&v);
                    changed = true;
                }
            }
            small(ui, "Jointures");
            if let Some(v) = joins(app, ui, id.with("joins"), service, &sub, &push(&c.joins)) {
                next[i].joins = parse::<Vec<SqlJoin>>(&v);
                changed = true;
            }
            small(ui, "Conditions");
            if let Some(v) = conditions(
                app,
                ui,
                id.with("where"),
                Some(&sub),
                &push(&c.conditions),
                vars,
            ) {
                next[i].conditions = parse::<Vec<SqlCondition>>(&v);
                changed = true;
            }
            small(ui, "Tri");
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let none = "aucun tri".to_string();
                let mut options = vec![none.clone()];
                options.extend(cols.iter().cloned());
                let now = c.order_by.clone().unwrap_or_else(|| none.clone());
                let w = (ui.available_width() - 120.0).max(80.0);
                if let Some(v) = pick(ui, id.with("order"), &now, &options, w) {
                    next[i].order_by = (v != none).then_some(v);
                    changed = true;
                }
                if let Some(on) = widgets::check(ui, c.descending, "décroissant") {
                    next[i].descending = on;
                    changed = true;
                }
            });
            if c.order_by.is_some()
                && let Some(v) = then_by(ui, id.with("then"), &cols, &push(&c.then_by))
            {
                next[i].then_by = parse::<Vec<SqlSort>>(&v);
                changed = true;
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                small(ui, "Au plus par ligne parente");
                let now = c.limit.map(|n| n.to_string()).unwrap_or_default();
                if let Some(v) = entry(ui, id.with("limit"), &now, 90.0, 0.0, "toutes") {
                    let v = v.trim();
                    if let Ok(n) = v.parse::<u32>() {
                        next[i].limit = Some(n);
                        changed = true;
                    } else if v.is_empty() {
                        next[i].limit = None;
                        changed = true;
                    }
                }
            });
            small(ui, "Champs calculés par la base");
            if let Some(v) = computed(
                app,
                ui,
                id.with("computed"),
                &cols,
                &push(&c.computed),
                vars,
                "un champ calculé",
            ) {
                next[i].computed = parse(&v);
                changed = true;
            }
            small(ui, "Agrégats par ligne");
            if let Some(v) = aggregates(
                app,
                ui,
                id.with("aggregates"),
                service,
                &sub,
                &push(&c.aggregates),
                vars,
            ) {
                next[i].aggregates = parse(&v);
                changed = true;
            }
            small(ui, "Sous-listes de ces lignes");
            if let Some(v) = children(
                app,
                ui,
                id.with("children"),
                service,
                &sub,
                &push(&c.children),
                vars,
            ) {
                next[i].children = parse(&v);
                changed = true;
            }
        });
    }
    if let Some(i) = remove {
        next.remove(i);
        changed = true;
    }
    if link(ui, "+ Ajouter une sous-liste").clicked()
        && let Some(t) = all
            .iter()
            .find(|t| t.foreign_keys.iter().any(|fk| fk.ref_table == q.base))
            .or(all.iter().find(|t| t.name != q.base))
            .or(all.first())
    {
        next.push(blank_child("", &t.name, first_pair(q, t)));
        changed = true;
    }
    changed.then(|| push(&next))
}

fn blank_child(field: &str, table: &str, on: Vec<SqlJoinOn>) -> SqlChild {
    SqlChild {
        field: field.to_string(),
        table: table.to_string(),
        on,
        columns: vec![],
        column_as: Default::default(),
        joins: vec![],
        conditions: vec![],
        order_by: None,
        descending: false,
        then_by: vec![],
        limit: None,
        computed: vec![],
        aggregates: vec![],
        children: vec![],
    }
}
