//! Development aid: renders the window headless (wgpu, software Vulkan is fine) and writes one PNG per page.
//!
//! ```sh
//! SB_SHOTS=/tmp/shots cargo test -p service-builder --test screens -- --ignored --nocapture
//! ```
//!
//! * `SB_SHOTS`: the folder of the PNGs (default `target/shots`).
//! * `SB_PAGES`: the pages to render, comma separated, among `architecture,endpoint,mail,tables,agents,infra,projects,code`
//!   (default: all).
//! * `SB_SAMPLE=showcase`: the complete sample instead of the orders one. `SB_PROJECT=<file>`: a project file.
//! * `SB_SELECT=<service>`, `<topic.name>`, `domain:<Domain>` or `msg:<Message>`: selected on the canvas (inspector shown).
//! * `SB_ARRANGE=1`: the canvas laid out by domain.
//! * `SB_COPY=<service>`: copied, so that the left column offers to paste it; `SB_PASTE=1`: and pasted.
//! * `SB_GRAPHQL=<service>`: the service open on the GraphQL page (`SB_PAGES=graphql`).
//! * `SB_ROUTE=<Service>/<route>`: the route open on the API page.
//! * `SB_PDF=<Service>/<route>`: the first PDF document of the route open on the PDF page (`SB_PAGES=pdf`);
//!   `SB_PDF_SELECT=<step id>`: the block selected; `SB_PDF_SAMPLE=<file>`: the example data (JSON) of `input`.
//! * `SB_MAIL=<Service>/<topic>`: the mail open on the Mail page (default: the first mail of the first mail service).
//! * `SB_PROBLEMS=1`: the problems panel open.
//! * `SB_OPEN_ALL=1`: every card open. `SB_SIZE=1480x920`: the window size.

use std::path::PathBuf;

use egui_kittest::Harness;
use sb_egui::app::{App, Page};
use sb_egui::pages::canvas::{Sel, select};

/// Ignored by default: it needs a Vulkan device (lavapipe, `mesa-vulkan-drivers`, is enough).
#[test]
#[ignore]
fn screens() {
    // SAFETY: set before any thread of the app starts.
    unsafe {
        // Neither the projects nor the settings of the person who runs it.
        std::env::set_var("SB_NO_RESTORE", "1");
        let home = std::env::temp_dir().join(format!("sb-screens-{}", std::process::id()));
        std::env::set_var("XDG_CONFIG_HOME", home.join("config"));
        std::env::set_var("XDG_DATA_HOME", home.join("data"));
    }
    let dir = std::env::var("SB_SHOTS")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/shots"));
    std::fs::create_dir_all(&dir).unwrap();
    let (w, h) = std::env::var("SB_SIZE")
        .ok()
        .and_then(|s| {
            s.split_once('x')
                .map(|(a, b)| (a.parse().unwrap(), b.parse().unwrap()))
        })
        .unwrap_or((1480.0, 920.0));
    let pages = std::env::var("SB_PAGES")
        .unwrap_or("architecture,endpoint,mail,tables,agents,infra,projects,code".into());

    for name in pages.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let page = match name {
            "architecture" => Page::Architecture,
            "endpoint" => Page::Endpoint,
            "graphql" => Page::Graphql,
            "mail" => Page::Mail,
            "pdf" => Page::Pdf,
            "tables" => Page::Tables,
            "agents" => Page::Agents,
            "infra" => Page::Infra,
            "projects" => Page::Projects,
            "code" => Page::Code,
            other => panic!("unknown page {other}"),
        };
        let mut harness = Harness::builder()
            .with_size([w, h])
            .wgpu()
            .build_eframe(|cc| {
                let open = std::env::var("SB_PROJECT").ok().map(PathBuf::from);
                // A character no font has is drawn as a box, as in the app (the harness would panic).
                cc.egui_ctx
                    .set_missing_glyph_policy(eframe::egui::epaint::text::MissingGlyphPolicy::Tofu);
                let mut app = App::new(cc, open);
                if std::env::var("SB_SAMPLE").as_deref() == Ok("showcase") {
                    app.load_sample("showcase");
                }
                if std::env::var_os("SB_ARRANGE").is_some() {
                    app.edit(sb_egui::pages::domains::arrange);
                }
                if let Ok(name) = std::env::var("SB_SELECT") {
                    let sel = if let Some(m) = name.strip_prefix("msg:") {
                        app.open.insert(format!("msg:{m}"));
                        Sel::Messages(m.to_string())
                    } else if let Some(d) = name.strip_prefix("domain:") {
                        Sel::Domain(d.to_string())
                    } else if name.contains('.') {
                        Sel::Topic(name)
                    } else {
                        Sel::Service(name)
                    };
                    select(&mut app, Some(sel));
                }
                if let Ok(name) = std::env::var("SB_COPY") {
                    app.copy_service(&name);
                    if std::env::var_os("SB_PASTE").is_some() {
                        app.paste_service();
                    }
                }
                if let Ok(service) = std::env::var("SB_GRAPHQL") {
                    sb_egui::pages::graphql::open(&mut app, &service);
                }
                if let Ok(route) = std::env::var("SB_ROUTE")
                    && let Some((svc, r)) = route.split_once('/')
                {
                    sb_egui::pages::endpoint::open(&mut app, svc, r);
                }
                if page == Page::Mail {
                    let p = app.project();
                    let wanted = std::env::var("SB_MAIL").ok();
                    let found = p.services.iter().enumerate().find_map(|(si, s)| {
                        s.consumers
                            .iter()
                            .filter(|_| s.kind == sb_model::ServiceKind::Mta)
                            .find(|c| {
                                wanted
                                    .as_deref()
                                    .is_none_or(|w| w == format!("{}/{}", s.name, c.topic))
                            })
                            .map(|c| (si, c.topic.clone()))
                    });
                    if let Some((si, topic)) = found {
                        sb_egui::pages::mailcanvas::open(&mut app, si, &topic);
                    }
                }
                if page == Page::Pdf
                    && let Ok(route) = std::env::var("SB_PDF")
                    && let Some((svc, r)) = route.split_once('/')
                {
                    let p = app.project();
                    let found = p
                        .services
                        .iter()
                        .position(|s| s.name == svc)
                        .and_then(|si| {
                            let ri = p.services[si].routes.iter().position(|x| x.name == r)?;
                            let flow = sb_egui::pages::steps::Flow::Route(ri);
                            let doc = sb_egui::pages::pdfcanvas::first_document(&p, si, flow)?;
                            Some((si, flow, doc))
                        });
                    if let Some((si, flow, doc)) = found {
                        sb_egui::pages::pdfcanvas::open(&mut app, si, flow, &doc);
                        if let Ok(id) = std::env::var("SB_PDF_SELECT") {
                            sb_egui::pages::pdfcanvas::select(&mut app, &id);
                        }
                        if let Ok(file) = std::env::var("SB_PDF_SAMPLE") {
                            let text = std::fs::read_to_string(file).expect("the example data");
                            sb_egui::pages::pdfcanvas::set_sample(&mut app, &text);
                        }
                    }
                }
                app.problems_open = std::env::var_os("SB_PROBLEMS").is_some();
                app.page = page;
                app
            });
        harness
            .ctx
            .set_missing_glyph_policy(eframe::egui::epaint::text::MissingGlyphPolicy::Tofu);
        // Let the analysis come back and the icons load.
        for _ in 0..6 {
            harness.run_steps(2);
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        harness.state_mut().page = page;
        harness.run_steps(3);
        let image = harness.render().expect("render");
        let path = dir.join(format!("{name}.png"));
        image.save(&path).unwrap();
        eprintln!("wrote {}", path.display());
    }
}
