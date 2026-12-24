//! The path of the arrows: horizontal and vertical segments, around the nodes. No window here, so it can be tested.
//!
//! Each arrow takes the cheapest of a set of simple paths (three segments, or five to go around something): short, with
//! few turns, and above all across no node. The segments of different arrows that then lie on top of each other are
//! spread side by side; arrows that leave the same handle, or reach the same one, keep sharing their trunk.
//!
//! Every path is worked out as if it left to the right and arrived from the left; the other directions are the same
//! problem mirrored or turned (`Turn`).

use super::graph::{Edge, EdgeKind, Graph, Id};

pub type Pt = (f64, f64);

/// How far an arrow goes straight out of a node, and into one, before it may turn.
const STUB: f64 = 26.0;
/// The space kept between an arrow and a node it goes around.
const CLEAR: f64 = 4.0;
/// Between two arrows side by side.
const LANE: f64 = 6.0;
/// What a turn costs, in units of length: a longer path with fewer turns reads better.
const TURN: f64 = 40.0;
/// What going behind a node costs: any reasonable detour is better.
const BEHIND: f64 = 2500.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Area {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

/// The direction an arrow is worked out in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Turn {
    /// Leaves on the right, arrives on the left.
    Right,
    /// Leaves on the left, arrives on the right.
    Left,
    /// Leaves at the bottom, arrives on top.
    Down,
    /// Leaves on top, arrives at the bottom.
    Up,
}

const TURNS: [Turn; 4] = [Turn::Right, Turn::Left, Turn::Down, Turn::Up];

impl Turn {
    /// To the space where the arrow goes to the right, and back (each one is its own inverse, but for `Up`).
    fn to(self, (x, y): Pt) -> Pt {
        match self {
            Turn::Right => (x, y),
            Turn::Left => (-x, y),
            Turn::Down => (y, x),
            Turn::Up => (-y, x),
        }
    }

    fn back(self, (x, y): Pt) -> Pt {
        match self {
            Turn::Right => (x, y),
            Turn::Left => (-x, y),
            Turn::Down => (y, x),
            Turn::Up => (y, -x),
        }
    }

    fn area(self, a: Area) -> Area {
        let (p, q) = (self.to((a.x0, a.y0)), self.to((a.x1, a.y1)));
        Area {
            x0: p.0.min(q.0),
            y0: p.1.min(q.1),
            x1: p.0.max(q.0),
            y1: p.1.max(q.1),
        }
    }
}

/// The nodes seen in one direction, and the lines between them an arrow may follow.
struct Scene {
    areas: Vec<Area>,
    xs: Vec<f64>,
    ys: Vec<f64>,
}

impl Scene {
    fn new(turn: Turn, nodes: &[Area]) -> Self {
        let areas: Vec<Area> = nodes.iter().map(|a| turn.area(*a)).collect();
        let lines = |ends: &dyn Fn(&Area) -> (f64, f64)| {
            let mut out: Vec<f64> = areas
                .iter()
                .flat_map(|a| {
                    let (lo, hi) = ends(a);
                    [lo - 24.0, lo - 12.0, hi + 12.0, hi + 24.0]
                })
                .collect();
            out.sort_by(f64::total_cmp);
            out.dedup_by(|a, b| (*a - *b).abs() < 3.0);
            out
        };
        let (xs, ys) = (lines(&|a| (a.x0, a.x1)), lines(&|a| (a.y0, a.y1)));
        Scene { areas, xs, ys }
    }

    /// How many nodes the segment goes behind, the node `skip` aside.
    fn crossed(&self, a: Pt, b: Pt, skip: Option<usize>) -> usize {
        let (x0, x1) = (a.0.min(b.0) - CLEAR, a.0.max(b.0) + CLEAR);
        let (y0, y1) = (a.1.min(b.1) - CLEAR, a.1.max(b.1) + CLEAR);
        self.areas
            .iter()
            .enumerate()
            .filter(|(i, r)| Some(*i) != skip && x0 < r.x1 && x1 > r.x0 && y0 < r.y1 && y1 > r.y0)
            .count()
    }

    /// The cheapest path from `s` (on the node `from`, going right) to `t` (on the node `to`, coming from the left).
    /// `near`: where on the way the turn should be when several places are as good, from 0 (the start) to 1 (the end).
    fn path(&self, from: usize, to: usize, s: Pt, t: Pt, near: f64) -> (f64, Vec<Pt>) {
        let mut best = (f64::INFINITY, vec![]);
        let cheapest = std::cell::Cell::new(f64::INFINITY);
        let mut consider = |pts: &[Pt], bias: f64| {
            let length: f64 = pts
                .windows(2)
                .map(|w| (w[0].0 - w[1].0).abs() + (w[0].1 - w[1].1).abs())
                .sum();
            let turns = pts
                .windows(3)
                .filter(|w| {
                    let flat = |a: Pt, b: Pt| (a.1 - b.1).abs() < 0.5;
                    let none = |a: Pt, b: Pt| flat(a, b) && (a.0 - b.0).abs() < 0.5;
                    !none(w[0], w[1]) && !none(w[1], w[2]) && flat(w[0], w[1]) != flat(w[1], w[2])
                })
                .count();
            let mut cost = length + turns as f64 * TURN + bias;
            let last = pts.len() - 2;
            for (i, w) in pts.windows(2).enumerate() {
                if cost >= best.0 {
                    return;
                }
                let skip = match i {
                    0 => Some(from),
                    _ if i == last => Some(to),
                    _ => None,
                };
                cost += self.crossed(w[0], w[1], skip) as f64 * BEHIND;
            }
            if cost < best.0 {
                best = (cost, pts.to_vec());
                cheapest.set(cost);
            }
        };

        // Two nodes close to each other: the turn is in the middle of what separates them.
        let gap = t.0 - s.0;
        let stub = if gap > 0.0 { STUB.min(gap / 2.0) } else { STUB };
        let (out, into) = (s.0 + stub, t.0 - stub);
        // Straight ahead, then across, then straight in.
        if out <= into {
            let wish = out + (into - out) * near;
            for x in [wish].iter().chain(&self.xs) {
                if *x >= out && *x <= into {
                    consider(&[s, (*x, s.1), (*x, t.1), t], (x - wish).abs() * 0.02);
                }
            }
        }
        // Around: out, along a free line, and in. The free line is above, below or between the nodes.
        let outs = [out, out + 24.0, out + 48.0];
        let intos = [into, into - 24.0, into - 48.0];
        // From the closest to the farthest: past the best path, the others are longer.
        let (above, below) = (s.1.min(t.1), s.1.max(t.1));
        let away = |y: f64| (above - y).max(y - below).max(0.0);
        let mut ys = vec![(above + below) / 2.0];
        ys.extend(&self.ys);
        ys.sort_by(|a, b| away(*a).total_cmp(&away(*b)));
        let straight = gap.abs() + below - above;
        for y in &ys {
            if straight + 2.0 * away(*y) >= cheapest.get() {
                break;
            }
            for a in outs {
                for b in intos {
                    consider(&[s, (a, s.1), (a, *y), (b, *y), (b, t.1), t], 0.0);
                }
            }
        }
        best
    }
}

/// Where on its side an arrow is attached, from the middle: arrows of different kinds do not share a handle.
fn handle(kind: EdgeKind, turn: Turn, leaves: bool) -> f64 {
    match (kind, turn) {
        (EdgeKind::Publish | EdgeKind::Consume, _) => 0.0,
        (EdgeKind::Live, _) => 12.0,
        // On a side, the calls are off the handle of the topics; the ones received are on the other half.
        (EdgeKind::Rpc, Turn::Right | Turn::Left) => {
            if leaves {
                24.0
            } else {
                -24.0
            }
        }
        (EdgeKind::Rpc, Turn::Down | Turn::Up) => {
            if leaves {
                12.0
            } else {
                -12.0
            }
        }
    }
}

/// The points of every arrow of the graph, from its start to its end, in the order of `graph.edges`: always horizontal
/// and vertical segments. An arrow whose node is missing has no point.
pub fn routes(g: &Graph) -> Vec<Vec<Pt>> {
    let areas: Vec<Area> = g
        .nodes
        .iter()
        .map(|n| Area {
            x0: n.x,
            y0: n.y,
            x1: n.x + n.w,
            y1: n.y + n.h,
        })
        .collect();
    let scenes: Vec<Scene> = TURNS.iter().map(|t| Scene::new(*t, &areas)).collect();
    let index = |id: Id| g.nodes.iter().position(|n| n.id == id);
    let mut out: Vec<Vec<Pt>> = g
        .edges
        .iter()
        .map(|e| {
            let (Some(from), Some(to)) = (index(e.from), index(e.to)) else {
                return vec![];
            };
            // The fan of a service leaves it as one trunk, the topics it reads reach it as one.
            let near = match e.kind {
                EdgeKind::Publish => 0.0,
                EdgeKind::Consume => 1.0,
                EdgeKind::Rpc | EdgeKind::Live => 0.5,
            };
            // Events go from left to right; a call takes the side that suits it.
            let allowed = if e.kind == EdgeKind::Rpc {
                &TURNS[..]
            } else {
                &TURNS[..1]
            };
            let mut best = (f64::INFINITY, vec![]);
            for (turn, scene) in TURNS.iter().zip(&scenes) {
                if !allowed.contains(turn) {
                    continue;
                }
                let (a, b) = (scene.areas[from], scene.areas[to]);
                let s = (a.x1, (a.y0 + a.y1) / 2.0 + handle(e.kind, *turn, true));
                let t = (b.x0, (b.y0 + b.y1) / 2.0 + handle(e.kind, *turn, false));
                let (cost, pts) = scene.path(from, to, s, t, near);
                if cost < best.0 {
                    best = (cost, pts.into_iter().map(|p| turn.back(p)).collect());
                }
            }
            tidy(best.1)
        })
        .collect();
    spread(&g.edges, &areas, &mut out);
    out
}

/// Without the points that add nothing: twice the same, or in the middle of a straight line.
fn tidy(pts: Vec<Pt>) -> Vec<Pt> {
    let same = |a: f64, b: f64| (a - b).abs() < 0.5;
    let mut out: Vec<Pt> = vec![];
    for p in pts {
        if let Some(l) = out.last_mut() {
            if same(l.0, p.0) && same(l.1, p.1) {
                continue;
            }
            // Two ends half a unit apart still make a straight line: the end of the arrow stays on its node.
            if same(l.0, p.0) {
                l.0 = p.0;
            } else if same(l.1, p.1) {
                l.1 = p.1;
            }
        }
        if let [.., a, b] = out[..]
            && ((a.0 == b.0 && b.0 == p.0) || (a.1 == b.1 && b.1 == p.1))
        {
            out.pop();
        }
        out.push(p);
    }
    out
}

/// A segment between two turns of an arrow, on the line `at` (an x when it is vertical, a y otherwise).
struct Piece {
    edge: usize,
    first: usize,
    vertical: bool,
    at: f64,
    lo: f64,
    hi: f64,
}

/// Spreads the segments that lie on top of each other. The first and last segments stay on their handle.
fn spread(edges: &[Edge], areas: &[Area], routes: &mut [Vec<Pt>]) {
    let mut pieces: Vec<Piece> = vec![];
    for (edge, pts) in routes.iter().enumerate() {
        for first in 1..pts.len().saturating_sub(2) {
            let (a, b) = (pts[first], pts[first + 1]);
            let vertical = a.0 == b.0;
            let (at, p, q) = if vertical {
                (a.0, a.1, b.1)
            } else {
                (a.1, a.0, b.0)
            };
            pieces.push(Piece {
                edge,
                first,
                vertical,
                at,
                lo: p.min(q),
                hi: p.max(q),
            });
        }
    }
    pieces.sort_by(|a, b| (a.vertical, a.at).partial_cmp(&(b.vertical, b.at)).unwrap());
    // Two arrows with the same start or the same end are one trunk.
    let trunk = |a: usize, b: usize| {
        let (a, b) = (&edges[a], &edges[b]);
        a.kind == b.kind && (a.from == b.from || a.to == b.to)
    };
    let meet = |a: &Piece, b: &Piece| a.lo < b.hi + LANE && b.lo < a.hi + LANE;

    let mut start = 0;
    while start < pieces.len() {
        let mut end = start + 1;
        while end < pieces.len()
            && pieces[end].vertical == pieces[start].vertical
            && pieces[end].at - pieces[end - 1].at < LANE
        {
            end += 1;
        }
        // Of the ones close to this line, those that touch each other share the room: a group each.
        let mut left: Vec<usize> = (start..end).collect();
        while let Some(seed) = left.first().copied() {
            let mut group = vec![seed];
            left.remove(0);
            let mut i = 0;
            while i < group.len() {
                let (near, far): (Vec<usize>, Vec<usize>) = left
                    .iter()
                    .partition(|k| meet(&pieces[**k], &pieces[group[i]]));
                group.extend(near);
                left = far;
                i += 1;
            }
            place(&pieces, &group, areas, &trunk, &meet, routes);
        }
        start = end;
    }
}

/// Gives each piece of a group its lane, in the room the nodes on both sides leave.
fn place(
    pieces: &[Piece],
    group: &[usize],
    areas: &[Area],
    trunk: &dyn Fn(usize, usize) -> bool,
    meet: &dyn Fn(&Piece, &Piece) -> bool,
    routes: &mut [Vec<Pt>],
) {
    let mut lanes: Vec<Vec<usize>> = vec![];
    for k in group {
        let fits = |lane: &Vec<usize>| {
            lane.iter().all(|other| {
                trunk(pieces[*k].edge, pieces[*other].edge) || !meet(&pieces[*k], &pieces[*other])
            })
        };
        match lanes.iter_mut().find(|l| fits(l)) {
            Some(lane) => lane.push(*k),
            None => lanes.push(vec![*k]),
        }
    }
    if lanes.len() < 2 {
        return;
    }
    let base = group.iter().map(|k| pieces[*k].at).sum::<f64>() / group.len() as f64;
    let (mut lo, mut hi) = (f64::NEG_INFINITY, f64::INFINITY);
    for k in group {
        let piece = &pieces[*k];
        for a in areas {
            let (a0, a1, b0, b1) = if piece.vertical {
                (a.x0, a.x1, a.y0, a.y1)
            } else {
                (a.y0, a.y1, a.x0, a.x1)
            };
            if piece.lo < b1 && piece.hi > b0 {
                if a1 <= piece.at {
                    lo = lo.max(a1 + CLEAR);
                } else if a0 >= piece.at {
                    hi = hi.min(a0 - CLEAR);
                }
            }
        }
    }
    let gaps = (lanes.len() - 1) as f64;
    let step = LANE.min(((hi - lo) / gaps).max(1.0));
    let width = step * gaps;
    let from = (base - width / 2.0).min(hi - width).max(lo);
    for (i, lane) in lanes.iter().enumerate() {
        let at = from + step * i as f64;
        for k in lane {
            let piece = &pieces[*k];
            let pts = &mut routes[piece.edge];
            for p in &mut pts[piece.first..=piece.first + 1] {
                if piece.vertical {
                    p.0 = at;
                } else {
                    p.1 = at;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::graph::{Node, build};
    use super::*;

    fn node(id: Id, x: f64, y: f64, w: f64, h: f64) -> Node {
        Node {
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
        }
    }

    fn edge(from: Id, to: Id, kind: EdgeKind) -> Edge {
        Edge {
            from,
            to,
            kind,
            label: String::new(),
        }
    }

    fn graph(nodes: Vec<Node>, edges: Vec<Edge>) -> Graph {
        Graph {
            nodes,
            edges,
            frames: vec![],
        }
    }

    fn square(pts: &[Pt]) -> bool {
        pts.len() >= 2
            && pts
                .windows(2)
                .all(|w| (w[0].0 == w[1].0) != (w[0].1 == w[1].1))
    }

    /// The nodes, both ends aside, that a path goes behind.
    fn behind(g: &Graph, e: &Edge, pts: &[Pt]) -> usize {
        g.nodes
            .iter()
            .filter(|n| n.id != e.from && n.id != e.to)
            .filter(|n| {
                pts.windows(2).any(|w| {
                    w[0].0.min(w[1].0) < n.x + n.w
                        && w[0].0.max(w[1].0) > n.x
                        && w[0].1.min(w[1].1) < n.y + n.h
                        && w[0].1.max(w[1].1) > n.y
                })
            })
            .count()
    }

    const A: Id = Id::Service(0);
    const B: Id = Id::Topic(0);
    const C: Id = Id::Service(1);
    const D: Id = Id::Topic(1);

    #[test]
    fn an_arrow_is_straight_when_it_can_be_and_turns_at_right_angles_otherwise() {
        let g = graph(
            vec![
                node(A, 0.0, 0.0, 200.0, 100.0),
                node(B, 400.0, 0.0, 200.0, 100.0),
                node(C, 400.0, 300.0, 200.0, 100.0),
            ],
            vec![
                edge(A, B, EdgeKind::Publish),
                edge(A, C, EdgeKind::Live),
                edge(C, A, EdgeKind::Live),
            ],
        );
        let r = routes(&g);
        assert_eq!(r[0], [(200.0, 50.0), (400.0, 50.0)]);
        assert_eq!(r[1].len(), 4, "{:?}", r[1]);
        // Backwards: it leaves on the right all the same, goes around and arrives on the left.
        assert_eq!(r[2].first(), Some(&(600.0, 362.0)));
        assert_eq!(r[2].last(), Some(&(0.0, 62.0)));
        assert!(r.iter().all(|pts| square(pts)), "{r:?}");
    }

    #[test]
    fn two_nodes_side_by_side_are_joined_in_the_gap_between_them() {
        // A tall service whose handle is far under the topic next to it.
        let g = graph(
            vec![
                node(A, 0.0, 0.0, 200.0, 1200.0),
                node(B, 212.0, 0.0, 200.0, 78.0),
            ],
            vec![edge(A, B, EdgeKind::Publish)],
        );
        let at = [(200.0, 600.0), (206.0, 600.0), (206.0, 39.0), (212.0, 39.0)];
        assert_eq!(routes(&g)[0], at);
    }

    #[test]
    fn an_arrow_goes_around_the_node_on_its_way() {
        let g = graph(
            vec![
                node(A, 0.0, 0.0, 200.0, 100.0),
                node(B, 800.0, 0.0, 200.0, 100.0),
                node(C, 400.0, -100.0, 200.0, 300.0),
            ],
            vec![edge(A, B, EdgeKind::Publish)],
        );
        let r = routes(&g);
        assert!(square(&r[0]));
        assert_eq!(behind(&g, &g.edges[0], &r[0]), 0, "{:?}", r[0]);
    }

    #[test]
    fn arrows_of_different_nodes_do_not_lie_on_each_other_and_a_fan_keeps_its_trunk() {
        let g = graph(
            vec![
                node(A, 0.0, 0.0, 200.0, 100.0),
                node(C, 0.0, 200.0, 200.0, 100.0),
                node(B, 500.0, 400.0, 200.0, 100.0),
                node(D, 500.0, 600.0, 200.0, 100.0),
            ],
            vec![
                edge(A, B, EdgeKind::Publish),
                edge(A, D, EdgeKind::Publish),
                edge(C, D, EdgeKind::Publish),
            ],
        );
        let r = routes(&g);
        let turn = |i: usize| r[i][1].0;
        assert_eq!(turn(0), turn(1), "{r:?}");
        assert!((turn(1) - turn(2)).abs() >= 5.0, "{r:?}");
        assert!(r.iter().all(|pts| square(pts)));
    }

    #[test]
    fn every_arrow_of_the_samples_has_right_angles_only_and_ends_on_its_nodes() {
        for p in [sb_model::sample::orders(), sb_model::sample::showcase()] {
            let g = build(&p, &[]);
            let r = routes(&g);
            assert_eq!(r.len(), g.edges.len());
            let on = |id: Id, (x, y): Pt| {
                let n = g.node(id).unwrap();
                x >= n.x - 0.5 && x <= n.x + n.w + 0.5 && y >= n.y - 0.5 && y <= n.y + n.h + 0.5
            };
            for (e, pts) in g.edges.iter().zip(&r) {
                assert!(square(pts), "{e:?} {pts:?}");
                assert!(
                    on(e.from, pts[0]) && on(e.to, *pts.last().unwrap()),
                    "{e:?}"
                );
            }
            assert_eq!(r, routes(&g), "the same graph gives the same paths");
        }
    }
}
