//! The domains of the architecture: their panel in the inspector, their boxes on a service or a topic, and the layout
//! that puts the elements of a domain together (`arrange`).

use std::collections::BTreeMap;

use eframe::egui::{Color32, Ui, Vec2};
use sb_model::{Domain, Position, Project};

use super::canvas::{Sel, select};
use super::common::{
    commit_entry, danger_button, empty, field, icon_btn, link, section, separator, unique,
};
use super::graph::{self, Id};
use crate::app::App;
use crate::theme::*;
use crate::widgets;

/// The colours of the domains, in their order in the project. None is the colour of a kind of arrow.
const COLORS: [Color32; 8] = [
    hex(0x4fb3bf),
    hex(0xd17bd9),
    hex(0xb7c94c),
    hex(0xe58a7b),
    hex(0x6fa8ff),
    hex(0xc9a26b),
    hex(0x7fd1a0),
    hex(0xa9a4e8),
];

pub fn color(index: usize) -> Color32 {
    COLORS[index % COLORS.len()]
}

// ---- the layout ----

/// The height a column of nodes is filled to.
const COLUMN: f64 = 1000.0;
/// Between two columns, two nodes of a column, two groups side by side and two rows of groups: room for the arrows,
/// and between the groups for the frames.
const COLUMN_GAP: f64 = 110.0;
const NODE_GAP: f64 = 40.0;
const GROUP_GAP: f64 = 190.0;
const ROW_GAP: f64 = 200.0;
const NAME_ROOM: f64 = 480.0;

type Sizes = BTreeMap<Id, (f64, f64)>;

/// Nodes placed relative to their own corner, and the size they take.
#[derive(Default)]
struct Block {
    at: Vec<(Id, f64, f64)>,
    w: f64,
    h: f64,
}

impl Block {
    /// Puts `other` on the right, `gap` away.
    fn beside(&mut self, other: Block, gap: f64) {
        if other.at.is_empty() {
            return;
        }
        let x = if self.at.is_empty() {
            0.0
        } else {
            self.w + gap
        };
        let h = self.h.max(other.h);
        // Centred on each other: the arrows between them stay short.
        let (up, down) = ((h - self.h) / 2.0, (h - other.h) / 2.0);
        for n in &mut self.at {
            n.2 += up;
        }
        self.at
            .extend(other.at.into_iter().map(|(id, a, b)| (id, x + a, b + down)));
        (self.w, self.h) = (x + other.w, h);
    }
}

/// The nodes in columns no higher than `COLUMN` (a node higher than that has its own).
fn columns(ids: &[Id], sizes: &Sizes) -> Block {
    let mut out = Block::default();
    let mut column = Block::default();
    for id in ids {
        let (w, h) = sizes[id];
        let y = if column.at.is_empty() {
            0.0
        } else {
            column.h + NODE_GAP
        };
        if y > 0.0 && y + h > COLUMN {
            out.beside(std::mem::take(&mut column), COLUMN_GAP);
            (column.at, column.w, column.h) = (vec![(*id, 0.0, 0.0)], w, h);
        } else {
            column.at.push((*id, 0.0, y));
            (column.w, column.h) = (column.w.max(w), y + h);
        }
    }
    out.beside(column, COLUMN_GAP);
    out
}

/// The order of the domains of one group, such that those that share an element are next to each other.
fn order(domains: &[usize], cells: &[&Vec<usize>]) -> Vec<usize> {
    let spread = |order: &[usize]| -> usize {
        cells
            .iter()
            .filter(|c| c.len() > 1)
            .map(|c| {
                let at = || order.iter().enumerate().filter(|(_, d)| c.contains(d));
                let first = at().map(|(i, _)| i).min().unwrap_or(0);
                at().map(|(i, _)| i).max().unwrap_or(0) - first
            })
            .sum()
    };
    let mut out: Vec<usize> = vec![];
    for d in domains {
        let best = (0..=out.len())
            .rev()
            .map(|i| {
                let mut with = out.clone();
                with.insert(i, *d);
                (spread(&with), with)
            })
            .min_by_key(|(cost, _)| *cost);
        if let Some((_, with)) = best {
            out = with;
        }
    }
    out
}

/// Moves every node so that the elements of a domain are together, and those of two domains between them.
pub fn arrange(p: &mut Project) {
    let g = graph::build(p, &[]);
    let sizes: Sizes = g.nodes.iter().map(|n| (n.id, (n.w, n.h))).collect();
    // The nodes of the same domains make a cell.
    let mut cells: BTreeMap<Vec<usize>, Vec<Id>> = BTreeMap::new();
    for n in &g.nodes {
        cells.entry(n.domains.clone()).or_default().push(n.id);
    }
    // Domains that share a cell are laid out side by side: a group each.
    let mut groups: Vec<Vec<usize>> = vec![];
    for d in 0..p.domains.len() {
        let mut mine = vec![d];
        for cell in cells.keys().filter(|c| c.contains(&d)) {
            mine.extend(cell);
        }
        let (joined, apart): (Vec<_>, Vec<_>) = groups
            .into_iter()
            .partition(|g| g.iter().any(|x| mine.contains(x)));
        mine.extend(joined.into_iter().flatten());
        mine.sort_unstable();
        mine.dedup();
        groups = apart;
        groups.push(mine);
    }
    groups.sort();

    let cell = |ids: &[Id]| {
        // What comes from outside on the left, the services, then what they publish.
        let outside = |id: &Id| matches!(id, Id::Topic(t) if p.topics[*t].producers.is_empty());
        let of = |test: &dyn Fn(&Id) -> bool| -> Vec<Id> {
            ids.iter().copied().filter(|id| test(id)).collect()
        };
        let mut block = columns(&of(&outside), &sizes);
        block.beside(
            columns(&of(&|id| matches!(id, Id::Service(_))), &sizes),
            COLUMN_GAP,
        );
        block.beside(
            columns(
                &of(&|id| matches!(id, Id::Topic(_)) && !outside(id)),
                &sizes,
            ),
            COLUMN_GAP,
        );
        block
    };
    let mut blocks: Vec<Block> = vec![];
    for domains in &groups {
        let mut mine: Vec<&Vec<usize>> = cells
            .keys()
            .filter(|c| c.first().is_some_and(|d| domains.contains(d)))
            .collect();
        let line = order(domains, &mine);
        // A cell of several domains goes in the middle of them.
        let middle = |c: &Vec<usize>| {
            let sum: usize = c
                .iter()
                .filter_map(|d| line.iter().position(|x| x == d))
                .sum();
            sum as f64 / c.len() as f64
        };
        mine.sort_by(|a, b| middle(a).total_cmp(&middle(b)).then(a.cmp(b)));
        let mut block = Block::default();
        for c in mine {
            block.beside(cell(&cells[c]), GROUP_GAP);
        }
        blocks.push(block);
    }
    // What is in no domain comes last.
    if let Some(ids) = cells.get(&vec![]) {
        blocks.push(cell(ids));
    }

    // Seen from afar, the name of a small domain is wider than its frame: it needs the room.
    for b in &mut blocks {
        b.w = b.w.max(NAME_ROOM);
    }

    // The groups in rows, on a sheet a little wider than it is high.
    let area: f64 = blocks
        .iter()
        .map(|b| (b.w + GROUP_GAP) * (b.h + ROW_GAP))
        .sum();
    let sheet = blocks.iter().fold((area * 1.8).sqrt(), |w, b| w.max(b.w));
    let (mut x, mut y, mut row) = (0.0, 0.0, 0.0f64);
    for b in blocks.iter().filter(|b| !b.at.is_empty()) {
        if x > 0.0 && x + b.w > sheet {
            (x, y, row) = (0.0, y + row + ROW_GAP, 0.0);
        }
        for (id, dx, dy) in &b.at {
            let at = Position {
                x: (x + dx).round(),
                y: (y + dy).round(),
            };
            match id {
                Id::Service(i) => p.services[*i].position = at,
                Id::Topic(i) => p.topics[*i].position = at,
            }
        }
        x += b.w + GROUP_GAP;
        row = row.max(b.h);
    }
}

// ---- the panels ----

/// Adds a domain and shows its panel, where its members are ticked. `first`: what it starts with, a service or a topic
/// (`true`).
pub fn add(app: &mut App, first: Option<(&str, bool)>) {
    let mut name = String::new();
    app.edit(|p| {
        let taken: Vec<&str> = p.domains.iter().map(|d| d.name.as_str()).collect();
        name = unique("Domaine", &taken);
        p.domains.push(Domain {
            name: name.clone(),
            ..Default::default()
        });
        let index = p.domains.len() - 1;
        match first {
            Some((topic, true)) => p.set_topic_domain(index, topic, true),
            Some((service, false)) => p.set_service_domain(index, service, true),
            None => {}
        }
    });
    select(app, Some(Sel::Domain(name)));
}

/// The panel of a domain: its name, what is in it, the layout.
pub fn inspect(app: &mut App, ui: &mut Ui, name: &str) {
    let p = app.project();
    let Some(index) = p.domains.iter().position(|d| d.name == name) else {
        empty(ui, "Domaine introuvable.");
        return;
    };
    let renamed = section(
        ui,
        "Domaine",
        "domain",
        |_| {},
        |ui| {
            field(
                ui,
                "Nom",
                "Un cadre sur le canvas, pour lire l’architecture : rien ne change dans le code généré. Glissez son titre pour déplacer tout ce qu’il contient.",
                |ui| commit_entry(ui, ("domain-name", name), name, false, "", false),
            )
        },
    );
    if let Some(v) = renamed {
        if p.domains.iter().any(|d| d.name == v) {
            app.say(&format!("Le domaine {v} existe déjà."));
        } else {
            app.edit(|p| p.domains[index].name = v.clone());
            select(app, Some(Sel::Domain(v)));
        }
        return;
    }
    arrange_button(app, ui);

    separator(ui);
    let set = section(
        ui,
        "Services",
        "service",
        |_| {},
        |ui| {
            let mut set = None;
            empty(
                ui,
                "Un service qui travaille entre deux domaines se coche dans les deux : il se place là où leurs cadres se croisent.",
            );
            for s in &p.services {
                let mine = p.domains_of_service(&s.name);
                if let Some(v) =
                    widgets::check(ui, mine.contains(&index), also(&p, &s.name, &mine, index))
                {
                    set = Some((s.name.clone(), v));
                }
            }
            set
        },
    );
    if let Some((service, on)) = set {
        app.edit(|p| p.set_service_domain(index, &service, on));
    }

    separator(ui);
    let set = section(
        ui,
        "Topics",
        "topic",
        |_| {},
        |ui| {
            let mut set = None;
            empty(
                ui,
                "Un topic suit les services qui le produisent (à défaut, ceux qui le consomment). Cochez ou décochez-le pour le placer à la main.",
            );
            for t in &p.topics {
                let mine = p.domains_of_topic(&t.name);
                if let Some(v) =
                    widgets::check(ui, mine.contains(&index), also(&p, &t.name, &mine, index))
                {
                    set = Some((t.name.clone(), v));
                }
            }
            set
        },
    );
    if let Some((topic, on)) = set {
        app.edit(|p| p.set_topic_domain(index, &topic, on));
    }

    if danger_button(ui, "Supprimer le domaine").clicked() {
        app.edit(|p| {
            p.domains.remove(index);
        });
        select(app, None);
    }
}

/// The name of an element, with the other domains it is in.
fn also(p: &Project, name: &str, mine: &[usize], index: usize) -> String {
    let others: Vec<&str> = mine
        .iter()
        .filter(|d| **d != index)
        .map(|d| p.domains[*d].name.as_str())
        .collect();
    if others.is_empty() {
        name.to_string()
    } else {
        let also = if mine.contains(&index) { "aussi " } else { "" };
        format!("{name} · {also}dans {}", others.join(", "))
    }
}

fn arrange_button(app: &mut App, ui: &mut Ui) {
    if widgets::button(ui, "graph", "Ranger le canvas par domaine")
        .on_hover_text("Rapproche les éléments de chaque domaine, ceux de deux domaines entre les deux. Ctrl+Z rend les places d’avant.")
        .clicked()
    {
        app.edit(arrange);
        app.canvas.fit_all();
        app.say("Canvas rangé par domaine (Ctrl+Z pour revenir).");
    }
}

/// What a service (or a topic) is in: a box per domain of the project.
pub fn membership(app: &mut App, ui: &mut Ui, name: &str, topic: bool) {
    let p = app.project();
    let (mut set, mut new) = (None, false);
    section(
        ui,
        "Domaines",
        "domain",
        |ui| {
            new = icon_btn(ui, "plus", "Nouveau domaine", false).clicked();
        },
        |ui| {
            if p.domains.is_empty() {
                empty(
                    ui,
                    "Aucun domaine : créez-en un (+) pour regrouper des services et des topics dans un cadre.",
                );
            }
            let mine = if topic {
                p.domains_of_topic(name)
            } else {
                p.domains_of_service(name)
            };
            ui.horizontal_wrapped(|ui| {
                for (i, d) in p.domains.iter().enumerate() {
                    if let Some(v) = widgets::check(ui, mine.contains(&i), d.name.as_str()) {
                        set = Some((i, v));
                    }
                }
            });
        },
    );
    if let Some((i, on)) = set {
        app.edit(|p| {
            if topic {
                p.set_topic_domain(i, name, on)
            } else {
                p.set_service_domain(i, name, on)
            }
        });
    }
    if new {
        add(app, Some((name, topic)));
    }
}

/// The domains of the project, when nothing is selected.
pub fn overview(app: &mut App, ui: &mut Ui) {
    let p = app.project();
    let (mut new, mut open) = (false, None);
    section(
        ui,
        "Domaines",
        "domain",
        |ui| {
            new = icon_btn(ui, "plus", "Nouveau domaine", false).clicked();
        },
        |ui| {
            if p.domains.is_empty() {
                empty(
                    ui,
                    "Regroupez les services et les topics par domaine (Auth, Workspace…) : chacun devient un cadre sur le canvas.",
                );
            }
            for (i, d) in p.domains.iter().enumerate() {
                ui.horizontal(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(Vec2::splat(10.0), eframe::egui::Sense::hover());
                    ui.painter().rect_filled(rect, 3.0, color(i));
                    if link(ui, &d.name).clicked() {
                        open = Some(d.name.clone());
                    }
                });
            }
        },
    );
    if !p.domains.is_empty() {
        arrange_button(app, ui);
    }
    separator(ui);
    if new {
        add(app, None);
    } else if let Some(name) = open {
        select(app, Some(Sel::Domain(name)));
    }
}

#[cfg(test)]
mod tests {
    use super::super::graph::{Graph, build};
    use super::*;

    fn project() -> Project {
        let mut p = sb_model::sample::showcase();
        let names: Vec<String> = p.services.iter().map(|s| s.name.clone()).collect();
        assert!(names.len() >= 4, "{names:?}");
        let domain = |name: &str, services: &[&String]| Domain {
            name: name.into(),
            services: services.iter().map(|s| s.to_string()).collect(),
            topics: vec![],
        };
        // The second service works between the two first domains; the last ones are in none.
        p.domains = vec![
            domain("One", &[&names[0], &names[1]]),
            domain("Two", &[&names[1], &names[2]]),
            domain("Three", &[&names[3]]),
        ];
        p
    }

    fn inside(g: &Graph, id: Id, frame: usize) -> bool {
        let n = g.node(id).unwrap();
        let Some((x0, y0, x1, y1)) = g.frame_area(frame) else {
            return false;
        };
        n.x < x1 && n.x + n.w > x0 && n.y < y1 && n.y + n.h > y0
    }

    #[test]
    fn arranged_a_frame_holds_its_members_and_nothing_else() {
        let mut p = project();
        arrange(&mut p);
        let g = build(&p, &[]);
        for (i, f) in g.frames.iter().enumerate() {
            for n in &g.nodes {
                assert_eq!(
                    inside(&g, n.id, i),
                    n.domains.contains(&i),
                    "{} in {}",
                    n.name,
                    f.name
                );
            }
        }
        for (i, a) in g.nodes.iter().enumerate() {
            for b in &g.nodes[i + 1..] {
                assert!(
                    a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y,
                    "{} over {}",
                    a.name,
                    b.name
                );
            }
        }
        let before = p.clone();
        arrange(&mut p);
        assert_eq!(p, before, "arranged twice, nothing moves");
    }

    #[test]
    fn domains_that_share_an_element_are_next_to_each_other() {
        let shared = [vec![0, 2], vec![1, 3]];
        let cells: Vec<&Vec<usize>> = shared.iter().collect();
        let order = order(&[0, 1, 2, 3], &cells);
        let at = |d: usize| order.iter().position(|x| *x == d).unwrap();
        assert_eq!(at(0).abs_diff(at(2)), 1, "{order:?}");
        assert_eq!(at(1).abs_diff(at(3)), 1, "{order:?}");
    }
}
