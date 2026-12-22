//! The steps of a flow: where a list of steps is in the project, the variables a step can read, and the ids of steps.
//! The cards that draw and edit them are in `stepcards`.

use std::cell::Cell;
use std::rc::Rc;

use sb_app::scope::{loop_item, variables};
use sb_model::{Project, Step};

use crate::app::App;

#[derive(Clone, Copy)]
pub enum Flow {
    Rpc(usize),
    Route(usize),
    Consumer(usize),
    Job(usize),
    /// A fragment of the service: the steps its `include` steps play.
    Fragment(usize),
    /// A shared fragment of the project, played by any service. It belongs to no service: the `service` of its
    /// [`Loc`] is [`NO_SERVICE`].
    Shared(usize),
}

/// The `service` of the [`Loc`] of a shared fragment: no service has that index.
pub const NO_SERVICE: usize = usize::MAX;

/// A list of steps: the body of a flow, or one side of a branch inside it.
#[derive(Clone)]
pub struct Loc {
    pub service: usize,
    pub flow: Flow,
    /// From the body of the flow inwards: `(otherwise?, index of the branch)`.
    pub nest: Vec<(bool, usize)>,
}

impl Loc {
    pub fn inside_pub(&self, otherwise: bool, branch: usize) -> Loc {
        self.inside(otherwise, branch)
    }

    fn inside(&self, otherwise: bool, branch: usize) -> Loc {
        let mut nest = self.nest.clone();
        nest.push((otherwise, branch));
        Loc {
            nest,
            ..self.clone()
        }
    }
}

pub fn list_mut<'a>(p: &'a mut Project, loc: &Loc) -> Option<&'a mut Vec<Step>> {
    let Project {
        services,
        fragments,
        ..
    } = p;
    let mut steps = match loc.flow {
        Flow::Shared(i) => &mut fragments.get_mut(i)?.steps,
        flow => {
            let svc = services.get_mut(loc.service)?;
            match flow {
                Flow::Rpc(i) => &mut svc.rpcs.get_mut(i)?.steps,
                Flow::Route(i) => &mut svc.routes.get_mut(i)?.steps,
                Flow::Consumer(i) => &mut svc.consumers.get_mut(i)?.steps,
                Flow::Job(i) => &mut svc.jobs.get_mut(i)?.steps,
                Flow::Fragment(i) => &mut svc.fragments.get_mut(i)?.steps,
                Flow::Shared(_) => return None,
            }
        }
    };
    for &(otherwise, branch) in &loc.nest {
        match steps.get_mut(branch)? {
            Step::Branch {
                then, otherwise: o, ..
            } => steps = if otherwise { o } else { then },
            Step::ForEach { steps: body, .. } => steps = body,
            _ => return None,
        }
    }
    Some(steps)
}

/// The variables a step at `index` of this list can read.
pub fn vars_at(app: &App, loc: &Loc, index: usize) -> Vec<sb_app::scope::Var> {
    let p = &*app.project();
    let svc = p.services.get(loc.service);
    // A fragment reads what the handlers that play it give (kept until the project changes: every route is walked).
    let fragment = match loc.flow {
        Flow::Fragment(i) => svc.and_then(|s| s.fragments.get(i)).map(|f| (i, f)),
        Flow::Shared(i) => p.fragments.get(i).map(|f| (i, f)),
        _ => None,
    };
    let ambient: Option<Rc<Vec<sb_app::scope::Var>>> = fragment.map(|(i, f)| {
        let key = (app.state.generation, loc.service, i);
        AMBIENT.with_borrow_mut(|kept| match kept {
            Some((k, vars)) if *k == key => vars.clone(),
            _ => {
                let vars = Rc::new(sb_app::scope::fragment_ambient(p, svc, &f.name));
                *kept = Some((key, vars.clone()));
                vars
            }
        })
    });
    let (initial, mut list): (Option<String>, &[Step]) = match (fragment, svc) {
        (Some((_, f)), _) => (None, &f.steps[..]),
        (None, Some(svc)) => flow_steps(p, svc, loc.flow),
        (None, None) => return vec![],
    };
    vars_in(p, ambient, initial, &mut list, loc, index, svc)
}

/// The request and the steps of a flow of a service.
fn flow_steps<'a>(
    p: &'a Project,
    svc: &'a sb_model::Service,
    flow: Flow,
) -> (Option<String>, &'a [Step]) {
    match flow {
        Flow::Rpc(i) => svc
            .rpcs
            .get(i)
            .map(|r| (Some(r.request.clone()), &r.steps[..])),
        Flow::Route(i) => svc
            .routes
            .get(i)
            .map(|r| (Some(r.request.clone()), &r.steps[..])),
        Flow::Consumer(i) => svc
            .consumers
            .get(i)
            .map(|c| (p.topic(&c.topic).map(|t| t.message.clone()), &c.steps[..])),
        Flow::Job(i) => svc.jobs.get(i).map(|j| (None, &j.steps[..])),
        // What it can read depends on the handlers that include it: see `ambient` in `vars_at`.
        Flow::Fragment(i) => svc.fragments.get(i).map(|f| (None, &f.steps[..])),
        Flow::Shared(i) => p.fragments.get(i).map(|f| (None, &f.steps[..])),
    }
    .unwrap_or((None, &[]))
}

fn vars_in(
    p: &Project,
    ambient: Option<Rc<Vec<sb_app::scope::Var>>>,
    initial: Option<String>,
    list: &mut &[Step],
    loc: &Loc,
    index: usize,
    svc: Option<&sb_model::Service>,
) -> Vec<sb_app::scope::Var> {
    let mut list = *list;
    // What a fragment binds is visible after its `include`: the steps it stands for are read in its place.
    let played = |before: &[Step]| sb_app::scope::played(p, svc, before);
    // Variables are scoped to their block: what ran before, in the blocks that hold this one, then in this one.
    let mut before: Vec<Step> = vec![];
    for &(otherwise, branch) in &loc.nest {
        before.extend(list[..branch.min(list.len())].iter().cloned());
        match list.get(branch) {
            Some(Step::Branch {
                then, otherwise: o, ..
            }) => list = if otherwise { o } else { then },
            Some(Step::ForEach {
                item,
                list: items,
                steps: body,
                ..
            }) => {
                // The element is a variable of the body: a synthetic `let` stands for it.
                let known = match &ambient {
                    Some(given) => sb_app::scope::fragment_variables(p, given, &played(&before)),
                    None => variables(p, initial.as_deref(), &played(&before)),
                };
                before.push(loop_item(&known, item, items));
                list = body;
            }
            _ => return vec![],
        }
    }
    before.extend(list[..index.min(list.len())].iter().cloned());
    match &ambient {
        Some(given) => sb_app::scope::fragment_variables(p, given, &played(&before)),
        None => variables(p, initial.as_deref(), &played(&before)),
    }
}

thread_local! {
    /// What the fragment being edited is given, for `(generation of the project, service, fragment)`.
    #[allow(clippy::type_complexity)]
    static AMBIENT: std::cell::RefCell<Option<((u64, usize, usize), Rc<Vec<sb_app::scope::Var>>)>> =
        const { std::cell::RefCell::new(None) };
}

/// A short random id, unique enough within a project (the web editor uses 8 hex digits too).
pub fn new_id() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    thread_local!(static COUNTER: Cell<u64> = const { Cell::new(0) });
    let n = COUNTER.with(|c| {
        c.set(c.get() + 1);
        c.get()
    });
    let mut h = RandomState::new().build_hasher();
    h.write_u64(n);
    format!("{:08x}", h.finish() as u32)
}

/// Moves a step of the list at `loc` from `from` to `to`.
pub fn step_move(app: &mut App, loc: &Loc, from: usize, to: usize) {
    let loc = loc.clone();
    app.edit(move |p| {
        if let Some(v) = list_mut(p, &loc).filter(|v| from < v.len() && to < v.len()) {
            v.swap(from, to);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first rpc of the sample, with a branch (one step on each side) added at the end.
    fn with_branch() -> (Project, Loc, usize) {
        let mut p = sb_model::sample::orders();
        let log = |id: &str| sb_app::stepform::blank("log", id).unwrap();
        let rpcs = &mut p.services[0].rpcs[0].steps;
        rpcs.push(Step::Branch {
            id: "b1".into(),
            condition: sb_model::Condition::Raw {
                code: "true".into(),
            },
            then: vec![log("t1"), log("t2")],
            otherwise: vec![log("o1")],
            metric: None,
        });
        let at = rpcs.len() - 1;
        let root = Loc {
            service: 0,
            flow: Flow::Rpc(0),
            nest: vec![],
        };
        (p, root, at)
    }

    #[test]
    fn a_location_reaches_the_body_of_a_flow_and_the_sides_of_a_branch() {
        let (mut p, root, at) = with_branch();
        assert_eq!(list_mut(&mut p, &root.inside(false, at)).unwrap().len(), 2);
        assert_eq!(list_mut(&mut p, &root.inside(true, at)).unwrap().len(), 1);
        assert!(list_mut(&mut p, &root.inside(false, 0)).is_none());
        assert!(list_mut(&mut p, &root.inside(false, at + 100)).is_none());
        let missing = Loc {
            flow: Flow::Rpc(99),
            ..root
        };
        assert!(list_mut(&mut p, &missing).is_none());
    }

    #[test]
    fn ids_do_not_repeat() {
        let ids: std::collections::HashSet<String> = (0..500).map(|_| new_id()).collect();
        assert_eq!(ids.len(), 500);
    }
}
