//! What the steps of a handler do to its transaction: which need it, which write, which only wait or compute. The generator
//! opens, gives back and commits the transaction from this, and the validation warns from the same rules.

use crate::project::{SqlOp, Step};

/// Whether a step writes Rust of the project's own (a `code` step, a raw expression or condition): it may use `tx`.
pub fn has_raw(value: &impl serde::Serialize) -> bool {
    serde_json::to_string(value).is_ok_and(|json| json.contains("\"kind\":\"raw\""))
}

/// Whether a step, or one inside it, needs the transaction of the handler: everything but the checks and computations that
/// read the request and the variables only (a token, a rate limit, a hash, the cache, a refusal, the answer).
pub fn needs_tx(step: &Step) -> bool {
    match step {
        Step::Branch {
            condition,
            then,
            otherwise,
            ..
        } => has_raw(condition) || then.iter().chain(otherwise).any(needs_tx),
        Step::ForEach { list, steps, .. } => has_raw(list) || steps.iter().any(needs_tx),
        Step::Log { .. }
        | Step::Let { .. }
        | Step::Assign { .. }
        | Step::Append { .. }
        | Step::VerifyJwt { .. }
        | Step::RateLimit { .. }
        | Step::RequirePermission { .. }
        | Step::PasswordStrength { .. }
        | Step::HashPassword { .. }
        | Step::Sha256 { .. }
        | Step::RandomToken { .. }
        | Step::Encrypt { .. }
        | Step::Decrypt { .. }
        | Step::SignJwt { .. }
        | Step::CacheGet { .. }
        // A search goes to Meilisearch, not to the database.
        | Step::SearchQuery { .. }
        | Step::VerifyHmac { .. }
        | Step::Jwks { .. }
        | Step::ImageSniff { .. }
        | Step::XlsxRead { .. }
        | Step::ObjectPut { .. }
        | Step::ObjectGet { .. }
        | Step::ObjectDelete { .. }
        | Step::ObjectPresignGet { .. }
        | Step::ObjectPresignPut { .. }
        | Step::PdfDocument { .. }
        | Step::PdfText { .. }
        | Step::PdfColumns { .. }
        | Step::PdfTable { .. }
        | Step::PdfFields { .. }
        | Step::PdfImage { .. }
        | Step::PdfSeparator { .. }
        | Step::PdfRender { .. }
        // An outbound call above all: a connection of the pool is not held while another service answers.
        | Step::HttpCall { .. }
        | Step::CallRpc { .. }
        | Step::Respond { .. }
        | Step::Include { .. } => has_raw(step),
        // Its refusal opens one for the event it queues: Rust in the event is not Rust in the check.
        Step::VerifyPassword {
            password,
            stored,
            weakness,
            ..
        } => has_raw(password) || has_raw(stored) || has_raw(weakness),
        // The same for the event of a refusal.
        Step::Fail {
            params,
            retry_after,
            ..
        } => has_raw(params) || has_raw(retry_after),
        _ => true,
    }
}

/// Whether a step, and all those inside it, leave the database as it is and lock nothing in it: a handler made of such steps
/// has no WAL to wait for at its commit, and keeps the connections `eda_runtime::write_place` sets aside. A step that is not
/// named here writes, and so may one that holds Rust of the project's own.
pub fn only_reads(step: &Step) -> bool {
    match step {
        Step::Branch {
            condition,
            then,
            otherwise,
            ..
        } => !has_raw(condition) && then.iter().chain(otherwise).all(only_reads),
        Step::ForEach { list, steps, .. } => !has_raw(list) && steps.iter().all(only_reads),
        Step::Sql { op, lock, .. } => {
            matches!(op, SqlOp::Select | SqlOp::Count | SqlOp::Aggregate)
                && lock.is_none()
                && !has_raw(step)
        }
        // Its audit event goes through the outbox.
        Step::VerifyPassword { on_fail, .. } => {
            on_fail.as_ref().is_none_or(|f| f.publish.is_none()) && !has_raw(step)
        }
        Step::Fail { publish, .. } => publish.is_none() && !has_raw(step),
        // What is sent to the browsers and to the cache waits for the commit in memory; an RPC writes in the database of
        // the other service.
        Step::AuditRead { .. }
        | Step::CallRpc { .. }
        | Step::PublishLive { .. }
        | Step::LiveGrants { .. }
        | Step::SessionTrace { .. }
        | Step::SessionRevoke { .. }
        | Step::CacheSet { .. }
        | Step::CacheUpdate { .. }
        | Step::CacheDelete { .. } => !has_raw(step),
        _ => !needs_tx(step),
    }
}

/// Whether a place to write must be held before this step. A branch leaves it to its arms, unless its condition is Rust of
/// the project's own; a loop that writes takes it before its first turn; a password check only writes to refuse, and so does
/// a refusal that publishes: both take it there, in a loop too.
pub fn writes_itself(step: &Step) -> bool {
    match step {
        Step::Branch { condition, .. } => has_raw(condition),
        Step::ForEach { list, steps, .. } => has_raw(list) || steps.iter().any(writes_inside),
        Step::VerifyPassword { .. } | Step::Fail { .. } => needs_tx(step),
        _ => !only_reads(step),
    }
}

/// Whether a step writes, or one inside it, otherwise than to refuse.
fn writes_inside(step: &Step) -> bool {
    writes_itself(step)
        || match step {
            Step::Branch {
                then, otherwise, ..
            } => then.iter().chain(otherwise).any(writes_inside),
            _ => false,
        }
}

/// Whether the transaction must be open before this step, when it is not. A branch can leave it to its arms when each arm that
/// needs it also always answers (`GET /me`: the cache hit answers without one, the miss opens it for its select); a loop
/// cannot, it would open one per turn.
pub fn opens_here(step: &Step) -> bool {
    match step {
        Step::Branch {
            condition,
            then,
            otherwise,
            ..
        } => {
            let own = |arm: &[Step]| !arm.iter().any(needs_tx) || always_returns(arm);
            has_raw(condition) || !(own(then) && own(otherwise))
        }
        _ => needs_tx(step),
    }
}

/// Whether every path through these steps ends the handler with their last step (an answer, a refusal): the end of the
/// handler is then never reached, and is not written.
pub fn always_returns(list: &[Step]) -> bool {
    list.last().is_some_and(|step| match step {
        Step::Respond { .. } | Step::Fail { .. } => true,
        Step::Branch {
            then, otherwise, ..
        } => !otherwise.is_empty() && always_returns(then) && always_returns(otherwise),
        _ => false,
    })
}

/// Whether a step takes long without the database: it waits for its turn (`maxConcurrent`), for a password hash (slow on
/// purpose) or for another service. A connection held meanwhile is one the other requests do not have.
pub fn is_slow(step: &Step) -> bool {
    matches!(
        step,
        Step::PasswordStrength { .. }
            | Step::HashPassword { .. }
            | Step::VerifyPassword { .. }
            | Step::HttpCall { .. }
            | Step::CallRpc { .. }
            | Step::SearchQuery { .. }
            | Step::ObjectPut { .. }
            | Step::ObjectGet { .. }
            | Step::ObjectDelete { .. }
            // A workbook is inflated and read on a thread of its own, after waiting for its turn.
            | Step::XlsxRead { .. }
    )
}

/// Whether a transaction that has only read is given back before this step: a slow one, or a loop of them that never touches
/// the database (once, not at each turn). In `READ COMMITTED`, without a lock, each statement sees what is committed when it
/// runs, in one transaction or in two: nothing is lost.
pub fn gives_back(step: &Step) -> bool {
    if needs_tx(step) {
        return false;
    }
    let mut slow = is_slow(step);
    if let Step::ForEach { .. } = step {
        step.walk(&mut |s| slow |= is_slow(s));
    }
    slow
}

/// Where the transaction of a handler is, at one point of its steps.
#[derive(Clone, Copy, Default)]
struct At {
    open: bool,
    /// It wrote, or locked, or ran Rust of the project's own: all of it commits together, so it stays open to the end.
    kept: bool,
}

/// The slow steps that come once the transaction is open, with their path under `base` and whether it must be kept
/// meanwhile.
pub fn slow_steps<'a>(base: &str, steps: &'a [Step]) -> Vec<(String, &'a Step, bool)> {
    let mut found = vec![];
    visit(base, steps, &mut At::default(), &mut found);
    found
}

fn visit<'a>(
    base: &str,
    steps: &'a [Step],
    at: &mut At,
    found: &mut Vec<(String, &'a Step, bool)>,
) {
    for (i, step) in steps.iter().enumerate() {
        let path = format!("{base}/{i}");
        if at.open && is_slow(step) {
            found.push((path.clone(), step, at.kept || needs_tx(step)));
        }
        at.open |= opens_here(step);
        at.kept |= writes_itself(step);
        match step {
            Step::Branch {
                then, otherwise, ..
            } => {
                let before = *at;
                for (arm, name) in [(then, "then"), (otherwise, "otherwise")] {
                    let mut inside = before;
                    visit(&format!("{path}/{name}"), arm, &mut inside, found);
                    // What an arm that answers did is over with it.
                    at.kept |= inside.kept && !always_returns(arm);
                }
            }
            // A loop that writes has written from its second turn on: `kept` is set before its body.
            Step::ForEach { steps, .. } => visit(&format!("{path}/steps"), steps, at, found),
            _ => {}
        }
    }
}
