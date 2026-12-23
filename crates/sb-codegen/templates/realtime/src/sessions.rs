//! The sessions that are still alive, from the trace the API leaves in the key-value server each time it issues an access
//! token (sign-in, renewal, change of company): `<prefix>:<session>` = `{accountId, tenantId, exp}`, which expires with
//! that token.
//!
//! A stream lives longer than the token that opened it: when its deadline comes, the trace is read again instead of the
//! stream being closed. A session that is not renewed has a trace that stops moving, and its stream closes at the next
//! deadline. It is state with a lifetime, not a message: a renewal whose message was lost is seen all the same.
//!
//! A change of company and a revocation do not wait for the deadline: the API also says them on the channel (`session.traced`,
//! `session.untraced`), and leaves `{revoked: true}` in place of the trace of a revoked session. As a message can be lost, or come just before a stream opens with the old token, the trace is read once soon after a stream opens too.
//!
//! The traces are read in batches (`MGET`) over one connection that is shared and re-established by itself: 50 000
//! streams renewing every 5 minutes are about 170 keys a second, not 170 connections.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use redis::aio::ConnectionManager;
use serde::Deserialize;
use tokio::sync::OnceCell;
use uuid::Uuid;

use crate::{contract::SESSION_PREFIX, events::NO_TENANT};

/// Time allowed to a read, connection included: a store out of reach must not hold the sweeper.
const READ_TIMEOUT: Duration = Duration::from_secs(2);

/// What the API leaves under the key of a session.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
enum Stored {
    Trace(Trace),
    /// In place of the trace of a revoked session, for the life its trace had left.
    Revoked { revoked: bool },
}

impl Stored {
    fn state(&self, q: &Query, now: i64) -> State {
        match self {
            Stored::Trace(trace) => trace.state(q.account, q.tenant, now),
            Stored::Revoked { revoked: true } => State::Revoked,
            Stored::Revoked { revoked: false } => State::Ended,
        }
    }
}

/// The trace written by the API (camelCase JSON).
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Trace {
    pub account_id: Uuid,
    /// Absent in a system without companies.
    #[serde(default)]
    pub tenant_id: Option<Uuid>,
    /// Expiry of the last access token issued (unix seconds).
    pub exp: i64,
}

impl Trace {
    /// What the trace says of a stream of this account in this company.
    pub fn state(&self, account: Uuid, tenant: Uuid, now: i64) -> State {
        if self.account_id != account || self.exp <= now {
            State::Ended
        } else if self.tenant_id.unwrap_or(NO_TENANT) == tenant {
            State::Active { until: self.exp }
        } else {
            State::Elsewhere { until: self.exp, named: self.tenant_id.is_some() }
        }
    }
}

/// A session, seen from one of its streams.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Alive in the company of the stream, until then (unix seconds).
    Active { until: i64 },
    /// Alive, but not in the company of the stream: it changed company. `named`: the trace says which.
    Elsewhere { until: i64, named: bool },
    /// Revoked: the store says so, unlike a trace that is only missing.
    Revoked,
    /// No trace, expired, or another account.
    Ended,
}

/// A session to look up.
#[derive(Debug, Clone, Copy)]
pub struct Query {
    pub session: Uuid,
    pub account: Uuid,
    pub tenant: Uuid,
}

#[derive(Clone)]
enum Store {
    Server { client: redis::Client, connection: Arc<OnceCell<ConnectionManager>> },
    /// Tests: nothing to reach.
    Memory(Arc<Mutex<HashMap<Uuid, Stored>>>),
}

#[derive(Clone)]
pub struct Sessions {
    store: Store,
}

impl std::fmt::Debug for Sessions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sessions").finish_non_exhaustive()
    }
}

impl Sessions {
    /// Only checks the URL: the server is reached when it is needed, so the service starts before it is ready.
    pub fn new(url: &str) -> anyhow::Result<Self> {
        Ok(Self { store: Store::Server { client: redis::Client::open(url)?, connection: Arc::new(OnceCell::new()) } })
    }

    pub fn in_memory() -> Self {
        Self { store: Store::Memory(Arc::default()) }
    }

    /// Writes a trace (tests, on `in_memory`).
    pub fn record(&self, session: Uuid, trace: Trace) {
        if let Store::Memory(traces) = &self.store
            && let Ok(mut traces) = traces.lock()
        {
            traces.insert(session, Stored::Trace(trace));
        }
    }

    /// Revokes a session (tests, on `in_memory`).
    pub fn revoke(&self, session: Uuid) {
        if let Store::Memory(traces) = &self.store
            && let Ok(mut traces) = traces.lock()
        {
            traces.insert(session, Stored::Revoked { revoked: true });
        }
    }

    pub fn key(session: Uuid) -> String {
        format!("{SESSION_PREFIX}:{session}")
    }

    /// For each query, what became of its session. An error means the store could not be read: the sessions are neither
    /// alive nor dead, which is not the same thing.
    pub async fn states(&self, queries: &[Query], now: i64) -> anyhow::Result<Vec<State>> {
        if queries.is_empty() {
            return Ok(Vec::new());
        }
        let traces: Vec<Option<Stored>> = match &self.store {
            Store::Memory(traces) => {
                let traces = traces.lock().map_err(|_| anyhow::anyhow!("traces locked"))?;
                queries.iter().map(|q| traces.get(&q.session).cloned()).collect()
            }
            Store::Server { client, connection } => {
                let read = async {
                    let mut connection = connection
                        .get_or_try_init(|| ConnectionManager::new(client.clone()))
                        .await?
                        .clone();
                    let keys: Vec<String> = queries.iter().map(|q| Self::key(q.session)).collect();
                    let raw: Vec<Option<String>> = redis::cmd("MGET").arg(&keys).query_async(&mut connection).await?;
                    anyhow::Ok(raw)
                };
                let raw = tokio::time::timeout(READ_TIMEOUT, read).await??;
                raw.into_iter().map(|json| json.and_then(|j| serde_json::from_str::<Stored>(&j).ok())).collect()
            }
        };
        Ok(queries
            .iter()
            .zip(traces)
            .map(|(q, trace)| trace.map_or(State::Ended, |t| t.state(q, now)))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trace(account: Uuid, tenant: Uuid, exp: i64) -> Trace {
        Trace { account_id: account, tenant_id: Some(tenant), exp }
    }

    #[test]
    fn keys_are_scoped_by_session() {
        let session = Uuid::new_v4();
        assert_eq!(Sessions::key(session), format!("{SESSION_PREFIX}:{session}"));
    }

    #[test]
    fn it_reads_what_the_api_writes() {
        let (account, tenant) = (Uuid::new_v4(), Uuid::new_v4());
        let json = serde_json::json!({"accountId": account, "tenantId": tenant, "exp": 1_700_000_300});
        assert_eq!(serde_json::from_value::<Trace>(json).unwrap(), trace(account, tenant, 1_700_000_300));
    }

    #[test]
    fn it_tells_a_revoked_session_from_a_trace() {
        let (account, tenant) = (Uuid::new_v4(), Uuid::new_v4());
        let q = Query { session: Uuid::new_v4(), account, tenant };
        let read = |json: serde_json::Value| serde_json::from_str::<Stored>(&json.to_string()).unwrap().state(&q, 700);
        assert_eq!(read(serde_json::json!({"revoked": true})), State::Revoked);
        assert_eq!(read(serde_json::json!({"accountId": account, "tenantId": tenant, "exp": 1_000})), State::Active { until: 1_000 });
    }

    #[test]
    fn a_trace_without_a_company_vouches_for_a_stream_without_one_only() {
        let account = Uuid::new_v4();
        let t: Trace = serde_json::from_value(serde_json::json!({"accountId": account, "exp": 1_000})).unwrap();
        assert_eq!(t.state(account, NO_TENANT, 700), State::Active { until: 1_000 });
        assert_eq!(t.state(account, Uuid::new_v4(), 700), State::Elsewhere { until: 1_000, named: false });
        // And a trace with a company does not vouch for a stream that claims none.
        assert_eq!(trace(account, Uuid::new_v4(), 1_000).state(account, NO_TENANT, 700), State::Elsewhere { until: 1_000, named: true });
    }

    #[test]
    fn a_trace_vouches_for_its_account_and_company_until_it_expires() {
        let (account, tenant) = (Uuid::new_v4(), Uuid::new_v4());
        let t = trace(account, tenant, 1_000);
        assert_eq!(t.state(account, tenant, 700), State::Active { until: 1_000 });
        assert_eq!(t.state(account, tenant, 1_000), State::Ended);
        assert_eq!(t.state(account, Uuid::new_v4(), 700), State::Elsewhere { until: 1_000, named: true });
        assert_eq!(t.state(Uuid::new_v4(), tenant, 700), State::Ended);
    }

    #[tokio::test]
    async fn many_sessions_are_answered_in_one_call_in_the_order_asked() {
        let sessions = Sessions::in_memory();
        let now = chrono::Utc::now().timestamp();
        let (a, b, c) = ((Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4()), (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4()), (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4()));
        sessions.record(a.0, trace(a.1, a.2, now + 300));
        sessions.record(c.0, trace(c.1, c.2, now - 1));
        let q = |t: (Uuid, Uuid, Uuid)| Query { session: t.0, account: t.1, tenant: t.2 };
        let answers = sessions.states(&[q(a), q(b), q(c)], now).await.unwrap();
        assert_eq!(answers, vec![State::Active { until: now + 300 }, State::Ended, State::Ended]);
        assert!(sessions.states(&[], now).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_store_out_of_reach_is_an_error_not_a_dead_session() {
        let sessions = Sessions::new("redis://127.0.0.1:1").unwrap();
        let q = Query { session: Uuid::new_v4(), account: Uuid::new_v4(), tenant: Uuid::new_v4() };
        assert!(sessions.states(&[q], 0).await.is_err());
    }
}
