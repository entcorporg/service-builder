//! Every page of both samples, with every service, topic and message selected and every card open, must draw
//! without panicking; and the main edits (add, undo, redo) must change the project.

use egui_kittest::Harness;
use sb_egui::app::{App, Page};
use sb_egui::pages::canvas::{Sel, select};

const PAGES: [Page; 8] = [
    Page::Architecture,
    Page::Endpoint,
    Page::Mail,
    Page::Tables,
    Page::Agents,
    Page::Infra,
    Page::Projects,
    Page::Code,
];

fn harness(sample: &'static str) -> Harness<'static, App> {
    // SAFETY: set before the app starts its threads.
    unsafe {
        std::env::set_var("SB_OPEN_ALL", "1");
        // Neither the projects nor the settings of the person who runs the tests.
        std::env::set_var("SB_NO_RESTORE", "1");
        let home = std::env::temp_dir().join(format!("sb-smoke-{}", std::process::id()));
        std::env::set_var("XDG_CONFIG_HOME", home.join("config"));
        std::env::set_var("XDG_DATA_HOME", home.join("data"));
        for var in [
            "SB_S3_ENDPOINT",
            "SB_S3_BUCKET",
            "SB_S3_ACCESS_KEY",
            "SB_S3_SECRET_KEY",
        ] {
            std::env::remove_var(var);
        }
    }
    let mut h = Harness::builder()
        .with_size([1480.0, 920.0])
        .build_eframe(move |cc| {
            cc.egui_ctx
                .set_missing_glyph_policy(eframe::egui::epaint::text::MissingGlyphPolicy::Tofu);
            let mut app = App::new(cc, None);
            app.load_sample(sample);
            app
        });
    h.ctx
        .set_missing_glyph_policy(eframe::egui::epaint::text::MissingGlyphPolicy::Tofu);
    for _ in 0..4 {
        h.run_steps(2);
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    h
}

fn sweep(sample: &'static str) {
    let mut h = harness(sample);
    let p = h.state().project();
    let mut sels: Vec<Option<Sel>> = vec![None];
    sels.extend(
        p.services
            .iter()
            .map(|s| Some(Sel::Service(s.name.clone()))),
    );
    sels.extend(p.topics.iter().map(|t| Some(Sel::Topic(t.name.clone()))));
    sels.extend(
        p.messages
            .iter()
            .map(|m| Some(Sel::Messages(m.name.clone()))),
    );
    for sel in sels {
        select(h.state_mut(), sel);
        h.state_mut().page = Page::Architecture;
        h.run_steps(2);
    }
    for svc in &p.services {
        for r in &svc.routes {
            sb_egui::pages::endpoint::open(h.state_mut(), &svc.name, &r.name);
            h.run_steps(2);
        }
    }
    // The GraphQL page of each service: as it is, then exposed (a service without a table is a gateway).
    for svc in &p.services {
        sb_egui::pages::graphql::open(h.state_mut(), &svc.name);
        h.run_steps(2);
        let name = svc.name.clone();
        h.state_mut().edit(move |p| {
            if let Some(s) = p.services.iter_mut().find(|s| s.name == name) {
                s.graphql = true;
            }
        });
        h.run_steps(2);
        h.state_mut().undo();
    }
    for page in PAGES {
        h.state_mut().page = page;
        h.run_steps(2);
    }
}

#[test]
fn orders_every_page() {
    sweep("orders");
}

#[test]
fn showcase_every_page() {
    sweep("showcase");
}

#[test]
fn edit_undo_redo() {
    let mut h = harness("orders");
    let before = h.state().project().services.len();
    sb_egui::pages::palette::add_service(h.state_mut(), sb_model::ServiceKind::Standard);
    h.run_steps(2);
    assert_eq!(h.state().project().services.len(), before + 1);
    assert!(h.state().state.dirty);
    h.state_mut().undo();
    h.run_steps(2);
    assert_eq!(h.state().project().services.len(), before);
    h.state_mut().redo();
    h.run_steps(2);
    assert_eq!(h.state().project().services.len(), before + 1);
    sb_egui::pages::palette::add_topic(h.state_mut());
    h.run_steps(2);
    for page in PAGES {
        h.state_mut().page = page;
        h.run_steps(2);
    }
}

#[test]
fn drag_a_node_then_undo_with_the_keyboard() {
    use eframe::egui::{Key, Modifiers, pos2};
    let mut h = harness("orders");
    let position = |h: &Harness<'static, App>| {
        let p = h.state().project();
        p.services
            .iter()
            .find(|s| s.name == "Payments")
            .map(|s| (s.position.x, s.position.y))
    };
    let before = position(&h);
    // The Payments node, where the orders sample is fitted in a 1480×920 window.
    h.hover_at(pos2(620.0, 454.0));
    h.run_steps(2);
    h.drag_at(pos2(620.0, 454.0));
    h.run_steps(1);
    for i in 1..=10 {
        h.hover_at(pos2(620.0 + 4.0 * i as f32, 454.0 + 12.0 * i as f32));
        h.run_steps(1);
    }
    h.drop_at(pos2(660.0, 574.0));
    h.run_steps(3);
    let moved = position(&h);
    assert_ne!(moved, before, "the drag moves the node");
    // The canvas has the pointer and maybe the focus: the shortcuts must still work.
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    assert_eq!(position(&h), before, "Ctrl+Z undoes the move");
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    h.run_steps(2);
    assert_eq!(position(&h), moved, "Ctrl+Shift+Z redoes it");
}

/// The buttons of the toolbar do what the keyboard does, and say what they changed; Ctrl+Y redoes too.
#[test]
fn the_toolbar_undoes_and_redoes() {
    use eframe::egui::{Key, Modifiers};
    use egui_kittest::kittest::Queryable;
    let mut h = harness("orders");
    let count = |h: &Harness<'static, App>| h.state().project().topics.len();
    let before = count(&h);
    sb_egui::pages::palette::add_topic(h.state_mut());
    h.run_steps(2);
    assert_eq!(count(&h), before + 1);
    h.get_by_label("Annuler").click();
    h.run_steps(3);
    assert_eq!(count(&h), before);
    let said = h.state().toast.as_ref().map(|(t, _)| t.clone());
    assert_eq!(said.as_deref(), Some("Annulé : topic new.topic."));
    h.key_press_modifiers(Modifiers::COMMAND, Key::Y);
    h.run_steps(2);
    assert_eq!(count(&h), before + 1);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    h.get_by_label("Rétablir").click();
    h.run_steps(3);
    assert_eq!(count(&h), before + 1);
}

/// A domain is made from a service, holds what is ticked, is laid out, and is gone after as many undos.
#[test]
fn a_domain_is_made_filled_laid_out_and_undone() {
    use sb_egui::pages::domains;
    let mut h = harness("showcase");
    let start = h.state().project();
    let names: Vec<String> = start.services.iter().map(|s| s.name.clone()).collect();
    domains::add(h.state_mut(), Some((&names[0], false)));
    h.run_steps(2);
    let p = h.state().project();
    assert_eq!(p.domains[0].services, [names[0].clone()]);
    assert_eq!(
        h.state().canvas.selected,
        Some(Sel::Domain(p.domains[0].name.clone()))
    );
    domains::add(h.state_mut(), None);
    h.state_mut().edit(|p| {
        p.set_service_domain(1, &names[0], true);
        p.set_service_domain(1, &names[1], true);
    });
    h.state_mut().edit(domains::arrange);
    h.run_steps(3);
    assert_ne!(
        h.state().project().services[0].position,
        start.services[0].position
    );
    for sel in [
        None,
        Some(Sel::Domain(p.domains[0].name.clone())),
        Some(Sel::Service(names[0].clone())),
        Some(Sel::Topic(start.topics[0].name.clone())),
    ] {
        select(h.state_mut(), sel);
        h.run_steps(2);
    }
    // A service that goes leaves its domains.
    sb_egui::pages::editors::delete_service(h.state_mut(), 0);
    h.run_steps(2);
    let p = h.state().project();
    assert!(p.domains.iter().all(|d| !d.services.contains(&names[0])));
    for _ in 0..5 {
        h.state_mut().undo();
    }
    h.run_steps(2);
    assert_eq!(h.state().project(), start);
    assert_eq!(
        h.state().canvas.selected,
        Some(Sel::Topic(start.topics[0].name.clone()))
    );
}

/// The title of a frame drags everything in it, in one entry of the history.
#[test]
fn the_title_of_a_domain_moves_what_it_holds() {
    use eframe::egui::vec2;
    let mut h = harness("orders");
    sb_egui::pages::domains::add(h.state_mut(), Some(("Orders", false)));
    h.run_steps(3);
    let before = h.state().project();
    let at = h
        .state()
        .canvas
        .title_on_screen(0)
        .expect("the frame is drawn");
    h.hover_at(at);
    h.run_steps(2);
    h.drag_at(at);
    h.run_steps(1);
    for i in 1..=8 {
        h.hover_at(at + vec2(5.0 * i as f32, 3.0 * i as f32));
        h.run_steps(1);
    }
    h.drop_at(at + vec2(40.0, 24.0));
    h.run_steps(3);
    let after = h.state().project();
    let moved = |p: &sb_model::Project| {
        p.topics
            .iter()
            .map(|t| (t.name.clone(), t.position))
            .chain(p.services.iter().map(|s| (s.name.clone(), s.position)))
            .collect::<Vec<_>>()
    };
    for ((name, a), (_, b)) in moved(&before).into_iter().zip(moved(&after)) {
        let mine = !before.domains_of_topic(&name).is_empty()
            || !before.domains_of_service(&name).is_empty();
        assert_eq!(a != b, mine, "{name}: {a:?} {b:?}");
    }
    h.state_mut().undo();
    h.run_steps(1);
    assert_eq!(moved(&h.state().project()), moved(&before));
}

/// A mail of the mail service opens the Mail page on it, which draws (the preview paints every kind of block, including
/// the columns); an edit of the design reaches the HTML and the text derived from it, and the editor follows an undo.
/// Leaving the page closes the editor.
#[test]
fn the_mail_page_opens_draws_derives_and_closes() {
    let mut h = harness("showcase");
    let si = h
        .state()
        .project()
        .services
        .iter()
        .position(|s| s.name == "Mailer")
        .unwrap();
    // The inspector of the mail service lists its mails (no form, no link to another page).
    select(h.state_mut(), Some(Sel::Service("Mailer".into())));
    h.run_steps(2);
    sb_egui::pages::mailcanvas::open(h.state_mut(), si, "accounts.registered");
    h.run_steps(3);
    assert_eq!(h.state().page, Page::Mail);
    assert!(h.state().mail_editor.is_some());
    h.state_mut().edit(|p| {
        let t = &mut p.services[si].templates[0];
        let sb_model::MailBlock::Heading { text, .. } = &mut t.design.as_mut().unwrap().blocks[0]
        else {
            panic!("the first block is a heading")
        };
        *text = "Bonjour {{ name }}".into();
    });
    h.run_steps(3);
    let p = h.state().project();
    let (html, text) = p.services[si].templates[0].bodies();
    assert!(html.contains("Bonjour {{ name }}</h1>"));
    assert!(text.starts_with("Bonjour {{ name }}\n"));
    assert!(
        sb_model::validate(&p)
            .iter()
            .all(|d| d.severity != sb_model::Severity::Error)
    );
    // Undone, the editor shows the mail as it was; nothing it held is written back over the undo.
    h.state_mut().undo();
    h.run_steps(3);
    let (html, _) = h.state().project().services[si].templates[0].bodies();
    assert!(!html.contains("Bonjour {{ name }}</h1>"));
    h.state_mut().page = Page::Architecture;
    h.run_steps(2);
    assert!(h.state().mail_editor.is_none());
    let (html, _) = h.state().project().services[si].templates[0].bodies();
    assert!(!html.contains("Bonjour {{ name }}</h1>"));
}

/// The inspector of the mail service declares senders inline, and the mail editor's rule picks one; both draw and the
/// project stays valid, the choice following an undo.
#[test]
fn the_mail_service_declares_senders_and_a_rule_picks_one() {
    let mut h = harness("showcase");
    let si = h
        .state()
        .project()
        .services
        .iter()
        .position(|s| s.name == "Mailer")
        .unwrap();
    select(h.state_mut(), Some(Sel::Service("Mailer".into())));
    h.state_mut()
        .edit(|p| sb_egui::pages::mail::add_sender(p, si));
    h.run_steps(3);
    assert_eq!(h.state().project().services[si].senders.len(), 1);
    h.state_mut().edit(|p| {
        p.services[si].consumers[0].mail.as_mut().unwrap().sender = Some("expediteur".into());
    });
    // A mail that leaves from a user's mailbox shows where its failures are told.
    h.state_mut().edit(|p| {
        p.services[si].consumers[0].mail.as_mut().unwrap().mailbox = Some("user_id".into());
    });
    h.run_steps(3);
    sb_egui::pages::mailcanvas::open(h.state_mut(), si, "accounts.registered");
    h.run_steps(3);
    assert!(
        sb_model::validate(&h.state().project())
            .iter()
            .all(|d| d.severity != sb_model::Severity::Error)
    );
    h.state_mut().undo();
    h.state_mut().undo();
    h.run_steps(3);
    assert!(
        h.state().project().services[si].consumers[0]
            .mail
            .as_ref()
            .unwrap()
            .sender
            .is_none()
    );
}

/// Edits made in the editor in quick succession are one entry of the history.
#[test]
fn grouped_edits_are_one_undo() {
    let mut h = harness("orders");
    let before = h.state().project().name.clone();
    for name in ["a", "ab", "abc"] {
        h.state_mut().edit_grouped("name", |p| p.name = name.into());
    }
    assert_eq!(h.state().project().name, "abc");
    h.state_mut().undo();
    h.run_steps(1);
    assert_eq!(h.state().project().name, before);
}

/// Every field of a step is set with widgets: the ones that shape a query (a value of each kind the database computes,
/// measures, numbers and lists read from other tables) and a refusal are given a value on every step that has them,
/// then every route is drawn with its cards open.
#[test]
fn the_fields_that_shape_a_step_are_drawn() {
    use serde_json::{Value, json};
    let mut h = harness("showcase");
    let column = json!({"kind": "column", "column": "id"});
    let number = json!({"kind": "value", "value": {"kind": "literal", "value": 1}});
    let compare = json!({"kind": "compare", "op": "gt", "left": column, "right": number});
    let every_kind = json!([
        {"field": "a", "expr": {"kind": "arith", "op": "mul", "left": column, "right": number}},
        {"field": "b", "expr": {"kind": "and", "all": [compare, {"kind": "not", "expr": compare}]}},
        {"field": "c", "expr": {"kind": "or", "any": [{"kind": "isNull", "expr": column}]}},
        {"field": "d", "expr": {"kind": "case", "cases": [{"when": compare, "then": number}], "otherwise": column}},
        {"field": "e", "expr": {"kind": "coalesce", "args": [column, number]}},
        {"field": "f", "expr": {"kind": "bucket", "expr": column, "unit": "week", "timeZone": "Europe/Paris"}},
    ]);
    let on_fail = json!({
        "publish": {"topic": "orders.created", "payload": []},
        "fail": {"status": 401, "message": "no", "code": "REFUSE"}
    });
    fn walk(v: &mut Value, f: &dyn Fn(&mut serde_json::Map<String, Value>)) {
        match v {
            Value::Object(o) => {
                if o.contains_key("type") && o.contains_key("id") {
                    f(o);
                }
                o.values_mut().for_each(|x| walk(x, f));
            }
            Value::Array(a) => a.iter_mut().for_each(|x| walk(x, f)),
            _ => {}
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut project = serde_json::to_value(&*h.state().project()).unwrap();
    let seen_cell = std::cell::RefCell::new(&mut seen);
    walk(&mut project["services"], &|step| {
        let kind = step["type"].as_str().unwrap_or_default().to_string();
        let set: Vec<(&str, Value)> = match kind.as_str() {
            "sql" if step.get("op").and_then(Value::as_str) == Some("aggregate") => vec![
                ("groupBy", every_kind.clone()),
                (
                    "measures",
                    json!([{"field": "n", "func": "sum", "expr": column, "filter": compare}]),
                ),
            ],
            "sql" if step.get("op").is_none_or(|op| op == "select") => {
                let table = step["table"].clone();
                vec![
                    ("computed", every_kind.clone()),
                    (
                        "orderFrom",
                        json!({"key": {"kind": "path", "path": ""}, "choices": {"id": "id", "a": "a"}}),
                    ),
                    (
                        "where",
                        json!([{"column": "id", "test": "contains", "ignoreAccents": true, "optional": true,
                        "value": {"kind": "path", "path": ""}}]),
                    ),
                    (
                        "aggregates",
                        json!([{"field": "n", "func": "avg", "table": table, "on": [{"column": "id", "refColumn": "id"}],
                        "expr": column, "where": [], "filter": compare}]),
                    ),
                    (
                        "children",
                        json!([{"field": "rows", "table": table, "on": [{"column": "id", "refColumn": "id"}], "columns": ["id"],
                        "orderBy": "id", "computed": every_kind, "children": [
                            {"field": "more", "table": table, "on": [], "columns": []}
                        ]}]),
                    ),
                ]
            }
            "callRpc" | "httpCall" => vec![(
                "circuit",
                json!({"failures": 3, "windowSecs": 10, "openSecs": 20}),
            )],
            "checkQuota" => vec![("period", json!("day"))],
            "verifyPassword" | "totpVerify" | "recoveryCodeUse" | "passkeyLoginFinish" => {
                vec![("onFail", on_fail.clone())]
            }
            "fail" => vec![("publish", on_fail["publish"].clone())],
            "refreshRotate" => vec![("onReplay", on_fail.clone())],
            "passwordStrength" => vec![("inputs", json!([{"kind": "path", "path": ""}]))],
            "verifyJwt" => vec![(
                "otherIssuer",
                json!({"issuer": "x", "status": 403, "message": "m"}),
            )],
            _ => vec![],
        };
        for (key, value) in set {
            seen_cell.borrow_mut().insert(format!("{kind}.{key}"));
            step.insert(key.to_string(), value);
        }
    });
    // The example has a step for each of them: nothing here is drawn by chance.
    for wanted in [
        "sql.computed",
        "sql.orderFrom",
        "sql.aggregates",
        "sql.children",
        "sql.groupBy",
        "sql.measures",
        "callRpc.circuit",
        "httpCall.circuit",
        "checkQuota.period",
        "verifyPassword.onFail",
        "totpVerify.onFail",
        "recoveryCodeUse.onFail",
        "passkeyLoginFinish.onFail",
        "fail.publish",
        "refreshRotate.onReplay",
        "passwordStrength.inputs",
        "verifyJwt.otherIssuer",
    ] {
        assert!(seen.contains(wanted), "no step of the example has {wanted}");
    }
    let project: sb_model::Project = serde_json::from_value(project).unwrap();
    h.state_mut().edit(move |p| *p = project);
    let p = h.state().project();
    for svc in &p.services {
        for r in &svc.routes {
            sb_egui::pages::endpoint::open(h.state_mut(), &svc.name, &r.name);
            h.run_steps(2);
        }
        select(h.state_mut(), Some(Sel::Service(svc.name.clone())));
        h.state_mut().page = Page::Architecture;
        h.run_steps(2);
    }
}
