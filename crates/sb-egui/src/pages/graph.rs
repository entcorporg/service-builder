//! The architecture as a graph: one node per service and per topic, and the arrows that the project implies.
//! Arrows are never stored; they come from the producers of the topics, the `Publish` and `CallRpc` steps, and the
//! consumers. No window here, so the rules can be tested.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use sb_model::{Consumer, Diagnostic, Project, ServiceKind, Severity, Step};

use super::mail::{add_mail_event, consumer_name};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub enum Id {
    Service(usize),
    Topic(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tag {
    Rpc,
    Get,
    Post,
    OtherHttp,
    Kafka,
    Mail,
    Job,
    /// An event a real-time service pushes to the browsers: sent to it by a `publishLive` step.
    Live,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub tag: Tag,
    pub label: &'static str,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub id: Id,
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// `:50051`, `mta`, `sse`.
    pub badge: String,
    pub rows: Vec<Row>,
    /// Topics: the message, then the partitions.
    pub meta: Vec<String>,
    pub errors: usize,
    pub warnings: usize,
    /// The domains it is in, by index.
    pub domains: Vec<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EdgeKind {
    Publish,
    Consume,
    Rpc,
    /// A service sends events to a real-time service (`publishLive`, through the pub/sub of the key-value server).
    Live,
}

#[derive(Clone, Debug)]
pub struct Edge {
    pub from: Id,
    pub to: Id,
    pub kind: EdgeKind,
    pub label: String,
}

#[derive(Clone, Debug, Default)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    /// The domains of the project, in its order: each one is a frame around its nodes.
    pub frames: Vec<Frame>,
}

#[derive(Clone, Debug)]
pub struct Frame {
    pub name: String,
}

/// What is shown at full strength when something is selected, the rest fading.
#[derive(Debug, Default, PartialEq)]
pub struct Focus {
    pub nodes: HashSet<Id>,
    /// One per edge of the graph.
    pub edges: Vec<bool>,
}

/// `(min x, min y, max x, max y)`.
pub type Area = (f64, f64, f64, f64);

fn union(a: Option<Area>, b: Area) -> Option<Area> {
    Some(a.map_or(b, |a| {
        (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))
    }))
}

/// A line the node being moved is aligned on, from end to end of the two nodes it joins (canvas units).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Guide {
    /// `x`, from `y0` to `y1`.
    Vertical(f64, f64, f64),
    /// `y`, from `x0` to `x1`.
    Horizontal(f64, f64, f64),
}

pub const HEADER: f64 = 34.0;
pub const ROW: f64 = 22.0;
/// The height of the title of a frame, over its nodes.
pub const FRAME_TITLE: f64 = 26.0;
const SERVICE_W: f64 = 220.0;
const TOPIC_W: f64 = 210.0;

impl Graph {
    pub fn node(&self, id: Id) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// The node under a point of the canvas, the one drawn last (on top) first.
    pub fn hit(&self, x: f64, y: f64) -> Option<Id> {
        self.nodes
            .iter()
            .rev()
            .find(|n| x >= n.x && x <= n.x + n.w && y >= n.y && y <= n.y + n.h)
            .map(|n| n.id)
    }

    /// Where the node `id`, dragged to `at` (its top left corner), comes to rest: on each axis, when one of its edges
    /// or its middle is within `tolerance` of an edge or the middle of another node, it is pulled onto that line (the
    /// closest one wins). An edge is aligned on edges and a middle on middles: the arrows between a service and a topic
    /// join their middles, so they are straight when the middles are level. Gives the place and the lines to show.
    pub fn snap(&self, id: Id, at: (f64, f64), tolerance: f64) -> ((f64, f64), Vec<Guide>) {
        let Some(me) = self.node(id) else {
            return (at, vec![]);
        };
        // (distance to move by, the line, the other node)
        let mut best_x: Option<(f64, f64, &Node)> = None;
        let mut best_y: Option<(f64, f64, &Node)> = None;
        let closer = |best: &Option<(f64, f64, &Node)>, d: f64| {
            d.abs() <= tolerance && best.is_none_or(|(b, _, _)| d.abs() < b.abs())
        };
        for other in self.nodes.iter().filter(|n| n.id != id) {
            let mine_x = [at.0, at.0 + me.w / 2.0, at.0 + me.w];
            let theirs_x = [other.x, other.x + other.w / 2.0, other.x + other.w];
            let mine_y = [at.1, at.1 + me.h / 2.0, at.1 + me.h];
            let theirs_y = [other.y, other.y + other.h / 2.0, other.y + other.h];
            for (i, m) in mine_x.iter().enumerate() {
                for (j, t) in theirs_x.iter().enumerate() {
                    // A middle only goes with a middle.
                    if (i == 1) == (j == 1) && closer(&best_x, t - m) {
                        best_x = Some((t - m, *t, other));
                    }
                }
            }
            for (i, m) in mine_y.iter().enumerate() {
                for (j, t) in theirs_y.iter().enumerate() {
                    if (i == 1) == (j == 1) && closer(&best_y, t - m) {
                        best_y = Some((t - m, *t, other));
                    }
                }
            }
        }
        let x = at.0 + best_x.map_or(0.0, |(d, _, _)| d);
        let y = at.1 + best_y.map_or(0.0, |(d, _, _)| d);
        let mut guides = vec![];
        if let Some((_, line, other)) = best_x {
            guides.push(Guide::Vertical(
                line,
                y.min(other.y),
                (y + me.h).max(other.y + other.h),
            ));
        }
        if let Some((_, line, other)) = best_y {
            guides.push(Guide::Horizontal(
                line,
                x.min(other.x),
                (x + me.w).max(other.x + other.w),
            ));
        }
        ((x, y), guides)
    }

    /// The nodes and the frames, or nothing for an empty graph.
    pub fn bounds(&self) -> Option<Area> {
        let nodes = self.nodes.iter().map(|n| (n.x, n.y, n.x + n.w, n.y + n.h));
        let frames = (0..self.frames.len()).filter_map(|i| self.frame_area(i));
        nodes.chain(frames).fold(None, union)
    }

    /// The nodes of the domain `i`.
    pub fn members(&self, i: usize) -> impl Iterator<Item = &Node> {
        self.nodes.iter().filter(move |n| n.domains.contains(&i))
    }

    /// The frame of the domain `i`, title included: around its nodes, or nothing when it has none. The margins of
    /// neighbours differ a little, so that the frames of two domains that share a node do not lie on one line.
    pub fn frame_area(&self, i: usize) -> Option<Area> {
        let (x0, y0, x1, y1) = self
            .members(i)
            .map(|n| (n.x, n.y, n.x + n.w, n.y + n.h))
            .fold(None, union)?;
        let pad = 26.0 + 8.0 * (i % 3) as f64;
        Some((x0 - pad, y0 - pad - FRAME_TITLE, x1 + pad, y1 + pad))
    }

    /// The tab with the name of the domain `i`, at the top left of its frame. `scale`: how many times bigger it is
    /// (seen from afar, the names of the domains stay readable); it then goes up out of the frame.
    pub fn frame_title(&self, i: usize, scale: f64) -> Option<Area> {
        let (x0, y0, ..) = self.frame_area(i)?;
        let wide = 34.0 + self.frames[i].name.chars().count() as f64 * 8.5;
        let bottom = y0 + FRAME_TITLE;
        Some((x0, bottom - FRAME_TITLE * scale, x0 + wide * scale, bottom))
    }

    /// The domain whose title is under a point of the canvas.
    pub fn hit_title(&self, x: f64, y: f64, scale: f64) -> Option<usize> {
        (0..self.frames.len()).rev().find(|i| {
            self.frame_title(*i, scale)
                .is_some_and(|(x0, y0, x1, y1)| x >= x0 && x <= x1 && y >= y0 && y <= y1)
        })
    }

    /// What `ids` works with: its calls and its real-time events, both ways; the topics it publishes on, up to the
    /// services that consume them; the topics it consumes, back to the services that publish on them.
    pub fn focus(&self, ids: &[Id]) -> Focus {
        let mut nodes: HashSet<Id> = ids.iter().copied().collect();
        let mut edges: Vec<bool> = self
            .edges
            .iter()
            .map(|e| ids.contains(&e.from) || ids.contains(&e.to))
            .collect();
        // The topics at the other end of its own arrows: written to, read from.
        let far = |kind: EdgeKind| -> HashSet<Id> {
            self.edges
                .iter()
                .filter(|e| e.kind == kind)
                .filter_map(|e| match kind {
                    EdgeKind::Publish => ids.contains(&e.from).then_some(e.to),
                    _ => ids.contains(&e.to).then_some(e.from),
                })
                .collect()
        };
        let (written, read) = (far(EdgeKind::Publish), far(EdgeKind::Consume));
        for (e, on) in self.edges.iter().zip(&mut edges) {
            *on |= match e.kind {
                EdgeKind::Consume => written.contains(&e.from),
                EdgeKind::Publish => read.contains(&e.to),
                EdgeKind::Rpc | EdgeKind::Live => false,
            };
            if *on {
                nodes.extend([e.from, e.to]);
            }
        }
        Focus { nodes, edges }
    }
}

fn count(diagnostics: &[Diagnostic], prefix: &str) -> (usize, usize) {
    let mine = diagnostics
        .iter()
        .filter(|d| d.path == prefix || d.path.starts_with(&format!("{prefix}/")));
    mine.fold((0, 0), |(e, w), d| match d.severity {
        Severity::Error => (e + 1, w),
        Severity::Warning => (e, w + 1),
    })
}

pub fn build(project: &Project, diagnostics: &[Diagnostic]) -> Graph {
    let mut g = Graph {
        frames: project
            .domains
            .iter()
            .map(|d| Frame {
                name: d.name.clone(),
            })
            .collect(),
        ..Default::default()
    };
    let topic_index: BTreeMap<&str, usize> = project
        .topics
        .iter()
        .enumerate()
        .map(|(i, t)| (t.name.as_str(), i))
        .collect();
    let service_index: BTreeMap<&str, usize> = project
        .services
        .iter()
        .enumerate()
        .map(|(i, s)| (s.name.as_str(), i))
        .collect();

    // The steps a fragment brings publish, call and read keys like the others.
    let played = project.with_fragments();
    // The events each real-time service is sent, by the service that sends them (`publishLive`).
    let mut live: BTreeMap<&str, BTreeMap<&str, BTreeSet<usize>>> = BTreeMap::new();
    for (i, svc) in played.services.iter().enumerate() {
        for step in svc.handler_steps() {
            step.walk(&mut |s| {
                if let Step::PublishLive { service, event, .. } = s
                    && !service.is_empty()
                    && !event.is_empty()
                {
                    live.entry(service)
                        .or_default()
                        .entry(event)
                        .or_default()
                        .insert(i);
                }
            });
        }
    }

    for (i, svc) in project.services.iter().enumerate() {
        let mut rows = vec![];
        // A real-time service consumes no topic: what it pushes to the browsers comes from the pub/sub.
        // (Who sends each one is said by the arrow that arrives.)
        for event in live
            .get(svc.name.as_str())
            .into_iter()
            .flat_map(|e| e.keys())
        {
            rows.push(Row {
                tag: Tag::Live,
                label: "LIVE",
                text: event.to_string(),
            });
        }
        for r in &svc.rpcs {
            rows.push(Row {
                tag: Tag::Rpc,
                label: "RPC",
                text: r.name.clone(),
            });
        }
        for r in &svc.routes {
            let (tag, label) = match r.method {
                sb_model::HttpMethod::Get => (Tag::Get, "GET"),
                sb_model::HttpMethod::Post => (Tag::Post, "POST"),
                sb_model::HttpMethod::Put => (Tag::OtherHttp, "PUT"),
                sb_model::HttpMethod::Patch => (Tag::OtherHttp, "PATCH"),
                sb_model::HttpMethod::Delete => (Tag::OtherHttp, "DELETE"),
            };
            rows.push(Row {
                tag,
                label,
                text: r.path.clone(),
            });
        }
        for c in &svc.consumers {
            let mail = c.mail.is_some();
            rows.push(Row {
                tag: if mail { Tag::Mail } else { Tag::Kafka },
                label: if mail { "MAIL" } else { "KAFKA" },
                text: if mail {
                    c.topic.clone()
                } else {
                    c.name.clone()
                },
            });
        }
        for j in &svc.jobs {
            rows.push(Row {
                tag: Tag::Job,
                label: "TÂCHE",
                text: j.name.clone(),
            });
        }
        let (errors, warnings) = count(diagnostics, &format!("/services/{i}"));
        g.nodes.push(Node {
            id: Id::Service(i),
            name: svc.name.clone(),
            x: svc.position.x,
            y: svc.position.y,
            w: SERVICE_W,
            h: HEADER + rows.len().max(1) as f64 * ROW + 14.0,
            badge: match svc.kind {
                ServiceKind::Mta => "mta".into(),
                ServiceKind::Realtime => "sse".into(),
                ServiceKind::Standard => format!(":{}", svc.port),
            },
            rows,
            meta: vec![],
            errors,
            warnings,
            domains: project.domains_of_service(&svc.name),
        });
    }

    for (i, t) in project.topics.iter().enumerate() {
        let (errors, warnings) = count(diagnostics, &format!("/topics/{i}"));
        let key = t
            .key_field
            .as_ref()
            .map_or(String::new(), |k| format!(" · clé {k}"));
        g.nodes.push(Node {
            id: Id::Topic(i),
            name: t.name.clone(),
            x: t.position.x,
            y: t.position.y,
            w: TOPIC_W,
            h: HEADER + 44.0,
            badge: String::new(),
            rows: vec![],
            meta: vec![
                t.message.clone(),
                format!(
                    "{} partition{}{key}",
                    t.partitions,
                    if t.partitions > 1 { "s" } else { "" }
                ),
            ],
            errors,
            warnings,
            domains: project.domains_of_topic(&t.name),
        });
    }

    for (i, svc) in played.services.iter().enumerate() {
        // Declared producers and publishing steps both draw the arrow (a step without a declaration is also an error).
        let mut published: BTreeSet<&str> = project
            .topics
            .iter()
            .filter(|t| t.producers.contains(&svc.name))
            .map(|t| t.name.as_str())
            .collect();
        let mut called: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        let handlers = svc
            .rpcs
            .iter()
            .map(|r| &r.steps)
            .chain(svc.routes.iter().map(|r| &r.steps))
            .chain(svc.consumers.iter().map(|c| &c.steps))
            .chain(svc.jobs.iter().map(|j| &j.steps));
        for steps in handlers {
            for step in steps {
                step.walk(&mut |s| {
                    if let Some(fail) = s.fail_publish()
                        && !fail.topic.is_empty()
                    {
                        published.insert(&fail.topic);
                    }
                    match s {
                        Step::Publish { topic, .. } if !topic.is_empty() => {
                            published.insert(topic);
                        }
                        Step::CallRpc {
                            service, method, ..
                        } if !service.is_empty() => {
                            called.entry(service).or_default().insert(method);
                        }
                        Step::HttpCall {
                            service: Some(service),
                            ..
                        } => {
                            called.entry(service).or_default().insert("HTTP");
                        }
                        _ => {}
                    }
                });
            }
        }
        for topic in published {
            if let Some(&t) = topic_index.get(topic) {
                g.edges.push(Edge {
                    from: Id::Service(i),
                    to: Id::Topic(t),
                    kind: EdgeKind::Publish,
                    label: String::new(),
                });
            }
        }
        for c in &svc.consumers {
            if let Some(&t) = topic_index.get(c.topic.as_str()) {
                g.edges.push(Edge {
                    from: Id::Topic(t),
                    to: Id::Service(i),
                    kind: EdgeKind::Consume,
                    label: String::new(),
                });
            }
        }
        // The keys of the tokens it checks, read from a topic: drawn like a consumer, which is what it is.
        for topic in svc.jwks_topics() {
            if let Some(&t) = topic_index.get(topic)
                && !svc.consumers.iter().any(|c| c.topic == topic)
            {
                g.edges.push(Edge {
                    from: Id::Topic(t),
                    to: Id::Service(i),
                    kind: EdgeKind::Consume,
                    label: String::new(),
                });
            }
        }
        // The events it sends to a real-time service.
        for (target, events) in &live {
            let mine: Vec<&str> = events
                .iter()
                .filter(|(_, senders)| senders.contains(&i))
                .map(|(event, _)| *event)
                .collect();
            if let (false, Some(&t)) = (mine.is_empty(), service_index.get(target)) {
                g.edges.push(Edge {
                    from: Id::Service(i),
                    to: Id::Service(t),
                    kind: EdgeKind::Live,
                    label: mine.join(", "),
                });
            }
        }
        for (target, methods) in called {
            if let Some(&t) = service_index.get(target) {
                g.edges.push(Edge {
                    from: Id::Service(i),
                    to: Id::Service(t),
                    kind: EdgeKind::Rpc,
                    label: methods.into_iter().collect::<Vec<_>>().join(", "),
                });
            }
        }
    }
    g
}

/// What drawing an arrow from `from` to `to` does to the project: a service that publishes on a topic becomes one of
/// its producers; a service that listens to a topic gets a consumer (or, for a mail service, a mail).
pub fn connect(p: &mut Project, from: Id, to: Id) -> Result<String, String> {
    match (from, to) {
        (Id::Service(s), Id::Topic(t)) => {
            let name = p.services.get(s).map(|x| x.name.clone()).ok_or("service inconnu")?;
            let topic = p.topics.get_mut(t).ok_or("topic inconnu")?;
            if topic.producers.contains(&name) {
                return Err(format!("{name} publie déjà sur {}.", topic.name));
            }
            topic.producers.push(name.clone());
            Ok(format!("{name} publie maintenant sur {}.", topic.name))
        }
        (Id::Topic(t), Id::Service(s)) => {
            let topic = p.topics.get(t).map(|x| x.name.clone()).ok_or("topic inconnu")?;
            let svc = p.services.get(s).ok_or("service inconnu")?;
            if svc.consumers.iter().any(|c| c.topic == topic) {
                return Err(format!("{} écoute déjà {topic}.", svc.name));
            }
            let (name, kind) = (svc.name.clone(), svc.kind);
            if kind == ServiceKind::Mta {
                add_mail_event(p, s, &topic);
            } else if kind == ServiceKind::Standard {
                let taken: Vec<String> = svc.consumers.iter().map(|c| c.name.clone()).collect();
                p.services[s].consumers.push(Consumer {
                    name: consumer_name(&topic, &taken),
                    topic: topic.clone(),
                    group_id: None,
                    idempotent_on: None,
                    retry: None,
                    mail: None,
                    steps: vec![],
                });
            } else {
                return Err(format!("{name} est prêt à l'emploi : il n'écoute aucun topic."));
            }
            Ok(format!("{name} écoute maintenant {topic}."))
        }
        _ => Err("Tracez d'un service vers un topic (il y publie), ou d'un topic vers un service (il l'écoute).".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dragged_node_is_pulled_onto_the_lines_of_its_neighbours() {
        let node = |id, x: f64, y: f64, w: f64, h: f64| Node {
            id,
            name: String::new(),
            x,
            y,
            w,
            h,
            badge: String::new(),
            rows: vec![],
            meta: vec![],
            errors: 0,
            warnings: 0,
            domains: vec![],
        };
        let g = Graph {
            nodes: vec![
                node(Id::Service(0), 100.0, 100.0, 220.0, 100.0),
                node(Id::Topic(0), 500.0, 300.0, 210.0, 78.0),
            ],
            edges: vec![],
            frames: vec![],
        };
        // Nothing near: it stays where it is dropped.
        assert_eq!(
            g.snap(Id::Topic(0), (500.0, 300.0), 8.0),
            ((500.0, 300.0), vec![])
        );
        // Its middle 5 under the middle of the service (150): pulled level, the arrow between them is straight.
        let (at, guides) = g.snap(Id::Topic(0), (500.0, 116.0), 8.0);
        assert_eq!(at, (500.0, 111.0));
        assert_eq!(guides, vec![Guide::Horizontal(150.0, 100.0, 710.0)]);
        // Its left edge 6 from the left edge of the service, far below: pulled on the column.
        let (at, guides) = g.snap(Id::Topic(0), (94.0, 400.0), 8.0);
        assert_eq!(at, (100.0, 400.0));
        assert_eq!(guides, vec![Guide::Vertical(100.0, 100.0, 478.0)]);
        // Both axes at once, and the closest line wins: top edges 2 apart rather than the middles 9 apart.
        let (at, guides) = g.snap(Id::Topic(0), (323.0, 102.0), 8.0);
        assert_eq!(at, (320.0, 100.0));
        assert_eq!(guides.len(), 2);
        // Out of reach, or a node that is gone: nothing moves.
        assert_eq!(g.snap(Id::Topic(0), (500.0, 140.0), 8.0).0, (500.0, 140.0));
        assert_eq!(g.snap(Id::Topic(9), (1.0, 2.0), 8.0), ((1.0, 2.0), vec![]));
    }

    #[test]
    fn a_realtime_service_shows_the_events_it_is_sent_and_who_sends_them() {
        let p = sb_model::sample::showcase();
        let g = build(&p, &[]);
        let (ri, rt) = p
            .services
            .iter()
            .enumerate()
            .find(|(_, s)| s.kind == ServiceKind::Realtime)
            .unwrap();
        let mut sent: BTreeSet<String> = BTreeSet::new();
        for svc in &p.with_fragments().services {
            for step in svc.handler_steps() {
                step.walk(&mut |s| {
                    if let Step::PublishLive { service, event, .. } = s
                        && *service == rt.name
                    {
                        sent.insert(event.clone());
                    }
                });
            }
        }
        assert!(
            !sent.is_empty(),
            "the showcase sends events to its real-time service"
        );
        let node = g.node(Id::Service(ri)).unwrap();
        let shown: BTreeSet<String> = node
            .rows
            .iter()
            .filter(|r| r.tag == Tag::Live)
            .map(|r| r.text.clone())
            .collect();
        assert_eq!(shown, sent);
        let arrows: Vec<&Edge> = g
            .edges
            .iter()
            .filter(|e| e.kind == EdgeKind::Live)
            .collect();
        assert!(!arrows.is_empty());
        assert!(
            arrows
                .iter()
                .all(|e| e.to == Id::Service(ri) && !e.label.is_empty())
        );
    }

    #[test]
    fn the_sample_draws_six_nodes_and_seven_arrows() {
        // The same numbers as the web editor's own test on this project.
        let g = build(&sb_model::sample::orders(), &[]);
        assert_eq!(g.nodes.len(), 6);
        assert_eq!(g.edges.len(), 7);
        assert!(g.edges.iter().any(|e| e.kind == EdgeKind::Publish));
        assert!(g.edges.iter().any(|e| e.kind == EdgeKind::Consume));
    }

    #[test]
    fn an_arrow_to_a_topic_that_does_not_exist_is_not_drawn() {
        let mut p = sb_model::sample::orders();
        let before = build(&p, &[]).edges.len();
        p.topics[0].name = "renamed.elsewhere".into();
        let after = build(&p, &[]).edges.len();
        assert!(after < before, "{after} < {before}");
    }

    #[test]
    fn the_top_most_node_is_hit_and_the_void_is_not() {
        let g = build(&sb_model::sample::orders(), &[]);
        let n = &g.nodes[0];
        assert_eq!(g.hit(n.x + 5.0, n.y + 5.0), Some(n.id));
        assert_eq!(g.hit(-5000.0, -5000.0), None);
        let (x0, y0, x1, y1) = g.bounds().unwrap();
        assert!(x1 > x0 && y1 > y0);
        assert!(Graph::default().bounds().is_none());
    }

    #[test]
    fn drawing_an_arrow_edits_the_project() {
        let mut p = sb_model::sample::orders();
        let svc = |p: &Project, n: &str| p.services.iter().position(|s| s.name == n).unwrap();
        let top = |p: &Project, n: &str| p.topics.iter().position(|t| t.name == n).unwrap();

        // Notifications starts to publish on orders.created.
        let (n, t) = (svc(&p, "Notifications"), top(&p, "orders.created"));
        let before = build(&p, &[]).edges.len();
        connect(&mut p, Id::Service(n), Id::Topic(t)).unwrap();
        assert_eq!(build(&p, &[]).edges.len(), before + 1);
        assert!(
            connect(&mut p, Id::Service(n), Id::Topic(t)).is_err(),
            "already done"
        );

        // Orders starts to listen to payments.failed.
        let (o, f) = (svc(&p, "Orders"), top(&p, "payments.failed"));
        connect(&mut p, Id::Topic(f), Id::Service(o)).unwrap();
        assert!(
            p.services[o]
                .consumers
                .iter()
                .any(|c| c.topic == "payments.failed")
        );
        assert!(connect(&mut p, Id::Topic(f), Id::Service(o)).is_err());

        // Two services, or two topics, are not connected by an arrow.
        assert!(connect(&mut p, Id::Service(o), Id::Service(n)).is_err());
        assert!(connect(&mut p, Id::Topic(t), Id::Topic(f)).is_err());
    }

    #[test]
    fn a_service_is_followed_through_its_topics_to_their_consumers() {
        let p = sb_model::sample::orders();
        let g = build(&p, &[]);
        let id = |n: &str| g.nodes.iter().find(|x| x.name == n).unwrap().id;
        let names = |f: &Focus| -> BTreeSet<String> {
            f.nodes
                .iter()
                .map(|i| g.node(*i).unwrap().name.clone())
                .collect()
        };
        // Orders publishes orders.created, which Payments consumes; Payments answers on its own topics.
        let f = g.focus(&[id("Orders")]);
        let shown = names(&f);
        for n in ["Orders", "orders.created", "Payments"] {
            assert!(shown.contains(n), "{n}: {shown:?}");
        }
        assert_eq!(f.edges.len(), g.edges.len());
        for (e, on) in g.edges.iter().zip(&f.edges) {
            let (a, b) = (id("Orders"), id("orders.created"));
            if e.from == a || e.to == a || e.from == b {
                assert!(on, "{e:?}");
            }
            if *on {
                assert!(f.nodes.contains(&e.from) && f.nodes.contains(&e.to));
            }
        }
        // A topic lights what touches it and no more.
        let topic = id("orders.created");
        let f = g.focus(&[topic]);
        for (e, on) in g.edges.iter().zip(&f.edges) {
            assert_eq!(*on, e.from == topic || e.to == topic, "{e:?}");
        }
    }

    #[test]
    fn a_consumer_is_followed_back_to_the_producers_and_not_to_the_other_consumers() {
        let node = |id, x: f64| Node {
            id,
            name: String::new(),
            x,
            y: 0.0,
            w: 200.0,
            h: 100.0,
            badge: String::new(),
            rows: vec![],
            meta: vec![],
            errors: 0,
            warnings: 0,
            domains: vec![],
        };
        let edge = |from, to, kind| Edge {
            from,
            to,
            kind,
            label: String::new(),
        };
        let (maker, reader, other) = (Id::Service(0), Id::Service(1), Id::Service(2));
        let t = Id::Topic(0);
        let g = Graph {
            nodes: [maker, reader, other, t].map(|i| node(i, 0.0)).to_vec(),
            edges: vec![
                edge(maker, t, EdgeKind::Publish),
                edge(t, reader, EdgeKind::Consume),
                edge(t, other, EdgeKind::Consume),
                edge(other, reader, EdgeKind::Rpc),
                edge(maker, other, EdgeKind::Live),
            ],
            frames: vec![],
        };
        assert_eq!(
            g.focus(&[reader]).edges,
            [true, true, false, true, false],
            "its topic, who fills it, who calls it"
        );
        assert_eq!(
            g.focus(&[maker]).edges,
            [true, true, true, false, true],
            "its topic up to every consumer, its events"
        );
    }

    #[test]
    fn a_frame_surrounds_the_nodes_of_its_domain() {
        let mut p = sb_model::sample::orders();
        p.domains = vec![
            sb_model::Domain {
                name: "Sales".into(),
                services: vec!["Orders".into()],
                topics: vec![],
            },
            sb_model::Domain {
                name: "Empty".into(),
                ..Default::default()
            },
        ];
        let g = build(&p, &[]);
        let (x0, y0, x1, y1) = g.frame_area(0).unwrap();
        let mine: Vec<&str> = g.members(0).map(|n| n.name.as_str()).collect();
        assert!(mine.contains(&"Orders") && mine.contains(&"orders.created"));
        for n in g.members(0) {
            assert!(n.x > x0 && n.y > y0 && n.x + n.w < x1 && n.y + n.h < y1);
        }
        assert_eq!(g.hit_title(x0 + 4.0, y0 + 4.0, 1.0), Some(0));
        assert_eq!(g.hit_title(x0 + 4.0, y1 - 4.0, 1.0), None);
        assert_eq!(g.frame_area(1), None, "nothing in it: no frame");
    }

    #[test]
    fn diagnostics_are_counted_on_their_node() {
        let d = |sev, path: &str| Diagnostic {
            severity: sev,
            code: "X".into(),
            message: String::new(),
            path: path.into(),
        };
        let g = build(
            &sb_model::sample::orders(),
            &[
                d(Severity::Error, "/services/0/rpcs/1"),
                d(Severity::Warning, "/services/0"),
                d(Severity::Error, "/services/10"),
            ],
        );
        assert_eq!((g.nodes[0].errors, g.nodes[0].warnings), (1, 1));
        assert_eq!((g.nodes[1].errors, g.nodes[1].warnings), (0, 0));
    }
}
