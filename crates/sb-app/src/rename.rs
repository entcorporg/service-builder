//! Renaming with its consequences: everything that refers to a name by that name follows it.
//!
//! The steps refer to topics, services, RPCs, tables and schemas by name, so a rename walks them as JSON, and only
//! touches the places that really hold that kind of name (a log text that happens to read like a topic is left alone).
//! The caller checks that the new name is valid and free.

use sb_model::{FieldType, Project, Step};
use serde_json::Value;

fn each_object(v: &mut Value, f: &mut impl FnMut(&mut serde_json::Map<String, Value>)) {
    match v {
        Value::Object(o) => {
            f(o);
            for child in o.values_mut() {
                each_object(child, f);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|c| each_object(c, f)),
        _ => {}
    }
}

fn set_if(o: &mut serde_json::Map<String, Value>, key: &str, from: &str, to: &str) {
    if o.get(key).and_then(Value::as_str) == Some(from) {
        o.insert(key.into(), to.into());
    }
}

/// Runs `f` on every object of `steps` (nested branches included).
fn rewrite(steps: &mut Vec<Step>, mut f: impl FnMut(&mut serde_json::Map<String, Value>)) {
    let Ok(mut json) = serde_json::to_value(&*steps) else {
        return;
    };
    each_object(&mut json, &mut f);
    if let Ok(new) = serde_json::from_value(json) {
        *steps = new;
    }
}

/// Runs `f` on an SQL step and on every list of children under it: they read alike (a table, joins, columns, conditions).
fn each_read(
    o: &mut serde_json::Map<String, Value>,
    f: &mut impl FnMut(&mut serde_json::Map<String, Value>),
) {
    f(o);
    for child in o
        .get_mut("children")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object_mut)
    {
        each_read(child, f);
    }
}

/// Runs `f` on the name of every column the SQL expressions under `v` read (`{ "kind": "column", "column": ... }`).
fn each_sql_column(v: &mut Value, f: &mut impl FnMut(&mut Value)) {
    each_object(v, &mut |o| {
        if o.get("kind").and_then(Value::as_str) == Some("column")
            && let Some(c) = o.get_mut("column")
        {
            f(c);
        }
    });
}

/// Runs `f` on the column of every condition of a `where`, alternatives (`or`) included.
fn each_condition_column(v: &mut Value, f: &mut impl FnMut(&mut Value)) {
    for cond in v.as_array_mut().into_iter().flatten() {
        if let Some(c) = cond.get_mut("column") {
            f(c);
        }
        if let Some(or) = cond.get_mut("or") {
            each_condition_column(or, f);
        }
    }
}

/// Runs `f` on what each sort of an `orderFrom` sorts on.
fn each_sort_choice(o: &mut serde_json::Map<String, Value>, f: impl FnMut(&mut Value)) {
    if let Some(choices) = o
        .get_mut("orderFrom")
        .and_then(|from| from.get_mut("choices"))
        .and_then(Value::as_object_mut)
    {
        choices.values_mut().for_each(f);
    }
}

/// What a read names beyond its columns, joins and conditions: the columns of its computed fields, groups and measures,
/// and what ties its aggregates and its children to it. `in_query` fixes a column name of the read itself; `in_table`
/// gives the fixer of the names inside an aggregate over `table`, and renames a `refColumn` of that table.
fn requalify_shape(
    o: &mut serde_json::Map<String, Value>,
    in_query: &mut impl FnMut(&mut Value),
    in_table: &mut impl FnMut(&str, &mut Value, bool),
) {
    for key in ["computed", "groupBy", "measures", "filter"] {
        if let Some(v) = o.get_mut(key) {
            each_sql_column(v, in_query);
        }
    }
    for agg in o
        .get_mut("aggregates")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        let table = agg["table"].as_str().unwrap_or_default().to_string();
        for on in agg["on"].as_array_mut().into_iter().flatten() {
            if let Some(c) = on.get_mut("column") {
                in_query(c);
            }
            if let Some(c) = on.get_mut("refColumn") {
                in_table(&table, c, true);
            }
        }
        if let Some(w) = agg.get_mut("where") {
            each_condition_column(w, &mut |c| in_table(&table, c, false));
        }
        for key in ["expr", "filter"] {
            if let Some(v) = agg.get_mut(key) {
                each_sql_column(v, &mut |c| in_table(&table, c, false));
            }
        }
    }
    for child in o
        .get_mut("children")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        let table = child["table"].as_str().unwrap_or_default().to_string();
        for on in child["on"].as_array_mut().into_iter().flatten() {
            if let Some(c) = on.get_mut("column") {
                in_query(c);
            }
            if let Some(c) = on.get_mut("refColumn") {
                in_table(&table, c, true);
            }
        }
    }
}

fn kind(o: &serde_json::Map<String, Value>) -> &str {
    o.get("type").and_then(Value::as_str).unwrap_or_default()
}

/// The step lists of every handler and fragment of the services accepted by `only`, and those of the shared
/// fragments when `shared` (what is renamed is known to the whole project, not to one service).
fn handlers(
    p: &mut Project,
    shared: bool,
    only: impl Fn(&str) -> bool,
) -> impl Iterator<Item = &mut Vec<Step>> {
    let Project {
        services,
        fragments,
        ..
    } = p;
    services
        .iter_mut()
        .filter(move |s| only(&s.name))
        .flat_map(|s| {
            s.rpcs
                .iter_mut()
                .map(|r| &mut r.steps)
                .chain(s.routes.iter_mut().map(|r| &mut r.steps))
                .chain(s.consumers.iter_mut().map(|c| &mut c.steps))
                .chain(s.jobs.iter_mut().map(|j| &mut j.steps))
                .chain(s.fragments.iter_mut().map(|f| &mut f.steps))
        })
        .chain(
            fragments
                .iter_mut()
                .filter(move |_| shared)
                .map(|f| &mut f.steps),
        )
}

/// The search steps of `service` that name the index `from` name `to` (the index itself is renamed by the caller).
pub fn search_index(service: &mut sb_model::Service, from: &str, to: &str) {
    let rename = |steps: &mut Vec<Step>| {
        rewrite(steps, |o| {
            if matches!(kind(o), "searchPut" | "searchDelete" | "searchQuery") {
                set_if(o, "index", from, to);
            }
        });
    };
    service.rpcs.iter_mut().for_each(|r| rename(&mut r.steps));
    service.routes.iter_mut().for_each(|r| rename(&mut r.steps));
    service
        .consumers
        .iter_mut()
        .for_each(|c| rename(&mut c.steps));
    service.jobs.iter_mut().for_each(|j| rename(&mut j.steps));
    service
        .fragments
        .iter_mut()
        .for_each(|f| rename(&mut f.steps));
}

pub fn message(p: &mut Project, from: &str, to: &str) {
    for m in &mut p.messages {
        if m.name == from {
            m.name = to.into();
        }
        for f in &mut m.fields {
            if let FieldType::Message { name } = &mut f.ty
                && name == from
            {
                *name = to.into();
            }
        }
    }
    for t in &mut p.topics {
        if t.message == from {
            t.message = to.into();
        }
    }
    for s in &mut p.services {
        for index in &mut s.search_indexes {
            if index.schema == from {
                index.schema = to.into();
            }
        }
        for r in &mut s.rpcs {
            if r.request == from {
                r.request = to.into();
            }
            if r.response == from {
                r.response = to.into();
            }
        }
        for r in &mut s.routes {
            if r.request == from {
                r.request = to.into();
            }
            if r.response == from {
                r.response = to.into();
            }
        }
    }
    for steps in handlers(p, true, |_| true) {
        rewrite(steps, |o| {
            match kind(o) {
                "sql" => set_if(o, "into", from, to),
                "verifyJwt" | "cacheGet" | "cacheSet" | "cacheUpdate" => {
                    set_if(o, "schema", from, to)
                }
                "httpCall" => set_if(o, "response", from, to),
                "xlsxRead" => {
                    set_if(o, "schema", from, to);
                    set_if(o, "rejectedSchema", from, to);
                }
                _ => {}
            }
            // A type written as `{ "kind": "message", "name": ... }`, in a `let` for instance.
            if o.get("kind").and_then(Value::as_str) == Some("message") {
                set_if(o, "name", from, to);
            }
            // An object built field by field names its schema.
            if o.get("kind").and_then(Value::as_str) == Some("object") {
                set_if(o, "schema", from, to);
            }
        });
    }
}

/// What names a field of the schema `message` outside the schemas: where `xlsxRead` says which cell fills it.
/// (The field itself is renamed by the caller.)
pub fn message_field(p: &mut Project, message: &str, from: &str, to: &str) {
    for steps in handlers(p, true, |_| true) {
        rewrite(steps, |o| {
            if kind(o) != "xlsxRead" || o.get("schema").and_then(Value::as_str) != Some(message) {
                return;
            }
            for entry in o
                .get_mut("fields")
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
                .filter_map(Value::as_object_mut)
            {
                set_if(entry, "field", from, to);
            }
        });
    }
}

pub fn topic(p: &mut Project, from: &str, to: &str) {
    for name in p.domains.iter_mut().flat_map(|d| &mut d.topics) {
        if name == from {
            *name = to.into();
        }
    }
    for t in &mut p.topics {
        if t.name == from {
            t.name = to.into();
        }
    }
    for s in &mut p.services {
        for c in &mut s.consumers {
            if c.topic == from {
                c.topic = to.into();
            }
        }
        for t in &mut s.templates {
            if t.event_type == from {
                t.event_type = to.into();
            }
        }
        // The topic the service publishes the keys of its tokens on.
        if let Some(publish) = &mut s.jwks_publish
            && publish.topic == from
        {
            publish.topic = to.into();
        }
        // The topic a mail service tells its failures on.
        if s.mail_failure_topic.as_deref() == Some(from) {
            s.mail_failure_topic = Some(to.into());
        }
    }
    for steps in handlers(p, true, |_| true) {
        rewrite(steps, |o| {
            if kind(o) == "publish" {
                set_if(o, "topic", from, to);
            }
            // The topic a token is checked with the keys of.
            if kind(o) == "verifyJwt"
                && let Some(Value::Object(source)) = o.get_mut("source")
                && source.get("kind").and_then(Value::as_str) == Some("topic")
            {
                set_if(source, "topic", from, to);
            }
            // The audit event of a refusing check.
            let field = match kind(o) {
                "verifyPassword" | "totpVerify" | "recoveryCodeUse" | "passkeyLoginFinish" => {
                    Some("onFail")
                }
                "refreshRotate" => Some("onReplay"),
                _ => None,
            };
            if kind(o) == "fail"
                && let Some(Value::Object(publish)) = o.get_mut("publish")
            {
                set_if(publish, "topic", from, to);
            }
            if let Some(field) = field
                && let Some(Value::Object(publish)) = o
                    .get_mut(field)
                    .and_then(Value::as_object_mut)
                    .and_then(|f| f.get_mut("publish"))
            {
                set_if(publish, "topic", from, to);
            }
        });
    }
}

pub fn service(p: &mut Project, from: &str, to: &str) {
    for name in p.domains.iter_mut().flat_map(|d| &mut d.services) {
        if name == from {
            *name = to.into();
        }
    }
    for s in &mut p.services {
        if s.name == from {
            s.name = to.into();
        }
    }
    for t in &mut p.topics {
        for producer in &mut t.producers {
            if producer == from {
                *producer = to.into();
            }
        }
    }
    for limit in &mut p.pods.traefik.rate_limits {
        if limit.service == from {
            limit.service = to.into();
        }
    }
    for steps in handlers(p, true, |_| true) {
        rewrite(steps, |o| {
            if matches!(
                kind(o),
                "callRpc"
                    | "httpCall"
                    | "publishLive"
                    | "liveGrants"
                    | "sessionTrace"
                    | "sessionRevoke"
            ) {
                set_if(o, "service", from, to);
            }
        });
    }
}

pub fn rpc(p: &mut Project, service: &str, from: &str, to: &str) {
    if let Some(r) = p
        .services
        .iter_mut()
        .find(|s| s.name == service)
        .and_then(|s| s.rpcs.iter_mut().find(|r| r.name == from))
    {
        r.name = to.into();
    }
    for steps in handlers(p, true, |_| true) {
        rewrite(steps, |o| {
            if kind(o) == "callRpc" && o.get("service").and_then(Value::as_str) == Some(service) {
                set_if(o, "method", from, to);
            }
        });
    }
}

pub fn table(p: &mut Project, service: &str, from: &str, to: &str) {
    if let Some(s) = p.services.iter_mut().find(|s| s.name == service) {
        for t in &mut s.tables {
            if t.name == from {
                t.name = to.into();
                record(&mut t.renamed_from, from, to);
            }
            for f in &mut t.foreign_keys {
                if f.ref_table == from {
                    f.ref_table = to.into();
                }
            }
        }
        s.dropped_tables.retain(|d| d != to);
    }
    for steps in handlers(p, false, |n| n == service) {
        rewrite(steps, |o| {
            if kind(o) == "sql" {
                // The primary key is named after its table.
                if o.get("table").and_then(Value::as_str) == Some(from) {
                    let (old, new) = (format!("{from}_pkey"), format!("{to}_pkey"));
                    let answers = o.get_mut("onConflict").and_then(Value::as_array_mut);
                    for a in answers
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_object_mut)
                    {
                        set_if(a, "constraint", &old, &new);
                    }
                }
                each_read(o, &mut |read| {
                    set_if(read, "table", from, to);
                    requalify(read, from, to);
                });
            }
        });
    }
}

/// The joins of an SQL step name tables, and the columns of a joined table are written `table.column`. The fields of the
/// row are named after the table (`table_column`), and the schemas they are converted into hold those names: the old name is
/// kept as the alias of the join so that nothing there changes.
fn requalify(o: &mut serde_json::Map<String, Value>, from: &str, to: &str) {
    let prefix = format!("{from}.");
    let fix = |v: &mut Value| {
        if let Some(rest) = v.as_str().and_then(|s| s.strip_prefix(&prefix)) {
            *v = format!("{to}.{rest}").into();
        }
    };
    let fix_key = |v: &mut Value, key: &str| {
        if let Some(c) = v.get_mut(key) {
            fix(c);
        }
    };
    if let Some(joins) = o.get_mut("joins").and_then(Value::as_array_mut) {
        for j in joins {
            if j["table"] == from {
                if j.get("alias").is_none_or(Value::is_null) {
                    j["alias"] = from.into();
                }
                j["table"] = to.into();
            }
            for on in j["on"].as_array_mut().into_iter().flatten() {
                fix_key(on, "column");
            }
        }
    }
    if let Some(c) = o.get_mut("columns").and_then(Value::as_array_mut) {
        c.iter_mut().for_each(fix);
    }
    rekey_aliases(o, |name| {
        name.strip_prefix(&prefix)
            .map(|rest| format!("{to}.{rest}"))
    });
    if let Some(c) = o.get_mut("orderBy") {
        fix(c);
    }
    each_sort_choice(o, fix);
    for k in o
        .get_mut("thenBy")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        fix_key(k, "column");
    }
    if let Some(w) = o.get_mut("where") {
        each_condition_column(w, &mut |c| fix(c));
    }
    // The aggregates over the renamed table, and every column written `table.column` in an expression.
    for agg in o
        .get_mut("aggregates")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object_mut)
    {
        set_if(agg, "table", from, to);
    }
    requalify_shape(o, &mut |c| fix(c), &mut |_, c, is_ref| {
        if !is_ref {
            fix(c);
        }
    });
}

/// The keys of `columnAs` name columns: they follow the rename. The names they give are the author's, they stay.
fn rekey_aliases(o: &mut serde_json::Map<String, Value>, new_key: impl Fn(&str) -> Option<String>) {
    if let Some(map) = o.get_mut("columnAs").and_then(Value::as_object_mut) {
        let old = std::mem::take(map);
        for (k, v) in old {
            map.insert(new_key(&k).unwrap_or(k), v);
        }
    }
}

/// Writes a rename in a journal of old names (oldest first). Going back to a name the thing already had cuts the history
/// there: a database at any of the names then reaches the current one, with no loop to replay.
fn record(history: &mut Vec<String>, from: &str, to: &str) {
    if let Some(at) = history.iter().position(|n| n == to) {
        history.truncate(at);
    } else if !history.iter().any(|n| n == from) {
        history.push(from.into());
    }
}

/// Renames a column and everything that names it: the other columns' constraints, the foreign keys that point at it, the
/// tenant column and the SQL steps on the table. The rename is recorded in the column's journal (`renamedFrom`), which
/// is what lets the migration rename the column of an existing database instead of adding an empty one.
pub fn column(p: &mut Project, service: &str, table: &str, from: &str, to: &str) {
    if let Some(s) = p.services.iter_mut().find(|s| s.name == service) {
        for t in &mut s.tables {
            if t.name == table {
                for c in &mut t.columns {
                    if c.name == from {
                        c.name = to.into();
                        record(&mut c.renamed_from, from, to);
                    }
                }
                let fix = |list: &mut Vec<String>| {
                    list.iter_mut()
                        .filter(|c| *c == from)
                        .for_each(|c| *c = to.into())
                };
                t.uniques.iter_mut().for_each(|u| fix(&mut u.columns));
                t.indexes.iter_mut().for_each(|i| fix(&mut i.columns));
                t.foreign_keys.iter_mut().for_each(|f| fix(&mut f.columns));
                if t.tenant_column.as_deref() == Some(from) {
                    t.tenant_column = Some(to.into());
                }
                t.dropped_columns.retain(|d| d != to);
            }
            for f in &mut t.foreign_keys {
                if f.ref_table == table {
                    f.ref_columns
                        .iter_mut()
                        .filter(|c| *c == from)
                        .for_each(|c| *c = to.into());
                }
            }
        }
    }
    let mut fields = vec![];
    for steps in handlers(p, false, |n| n == service) {
        let mut rows = vec![];
        rewrite(steps, |o| {
            if kind(o) == "sql" {
                each_read(o, &mut |read| {
                    requalify_shape_column(read, table, from, to);
                    requalify_column(read, table, from, to, &mut rows, &mut fields);
                });
            }
        });
        follow_row_fields(steps, &rows);
    }
    // The schemas the rows are converted into hold the field names: `<table>_<column>` follows the column.
    for m in &mut p.messages {
        for (message, old, new) in &fields {
            if m.name == *message && !m.fields.iter().any(|f| f.name == *new) {
                m.fields
                    .iter_mut()
                    .filter(|f| f.name == *old)
                    .for_each(|f| f.name = new.clone());
            }
        }
    }
}

/// The renamed column where a read names it beyond its own columns, joins and conditions: in its computed fields, its
/// groups and measures, and in what its aggregates and children are tied by and compute on.
fn requalify_shape_column(
    o: &mut serde_json::Map<String, Value>,
    table: &str,
    from: &str,
    to: &str,
) {
    let own = o.get("table").and_then(Value::as_str) == Some(table);
    let joined = o
        .get("joins")
        .and_then(Value::as_array)
        .is_some_and(|js| js.iter().any(|j| j["table"] == table));
    // `column` is the table `base` reads; `table.column` one it reads or joins.
    let fix = |v: &mut Value, own: bool, visible: bool| {
        let Some(name) = v.as_str() else { return };
        let new = match name.split_once('.') {
            Some((t, c)) if visible && t == table && c == from => Some(format!("{table}.{to}")),
            None if own && name == from => Some(to.to_string()),
            _ => None,
        };
        if let Some(new) = new {
            *v = new.into();
        }
    };
    requalify_shape(
        o,
        &mut |c| fix(c, own, own || joined),
        &mut |other, c, _| fix(c, other == table, other == table),
    );
}

/// What a flow reads of a renamed row field: `(name it binds, is it a list of rows, old field, new field)`.
type RowField = (String, bool, String, String);

/// What an SQL step names of a renamed column: the column of its own table (`column` or `table.column`) and of a joined
/// one (`table.column`), in the select, the conditions, the sort keys and the join pairs. The row field of a joined column
/// is `<alias or table>_<column>`: the rows the step binds are noted for [`follow_row_fields`] and the schema it fills
/// for the caller.
fn requalify_column(
    o: &mut serde_json::Map<String, Value>,
    table: &str,
    from: &str,
    to: &str,
    rows: &mut Vec<RowField>,
    fields: &mut Vec<(String, String, String)>,
) {
    let own = o.get("table").and_then(Value::as_str) == Some(table);
    let join = o
        .get("joins")
        .and_then(Value::as_array)
        .and_then(|js| js.iter().find(|j| j["table"] == table));
    if !own && join.is_none() {
        return;
    }
    let fix = |v: &mut Value| {
        let Some(name) = v.as_str() else { return };
        let new = match name.split_once('.') {
            Some((t, c)) if t == table && c == from => Some(format!("{table}.{to}")),
            None if own && name == from => Some(to.to_string()),
            _ => None,
        };
        if let Some(new) = new {
            *v = new.into();
        }
    };
    let fix_key = |v: &mut Value, key: &str| {
        if let Some(c) = v.get_mut(key) {
            fix(c);
        }
    };
    let aliased = o
        .get("columnAs")
        .and_then(Value::as_object)
        .is_some_and(|m| m.contains_key(&format!("{table}.{from}")));
    if let Some(j) = join.filter(|_| !own && !aliased) {
        let prefix = j.get("alias").and_then(Value::as_str).unwrap_or(table);
        let (old, new) = (format!("{prefix}_{from}"), format!("{prefix}_{to}"));
        let text = |k: &str| o.get(k).and_then(Value::as_str).map(str::to_string);
        if let Some(bind) = text("bind") {
            rows.push((
                bind,
                o.get("many") == Some(&Value::Bool(true)),
                old.clone(),
                new.clone(),
            ));
        }
        if let Some(last) = text("lastBind") {
            rows.push((last, false, old.clone(), new.clone()));
        }
        if let Some(message) = text("into") {
            fields.push((message, old, new));
        }
    }
    if let Some(joins) = o.get_mut("joins").and_then(Value::as_array_mut) {
        for j in joins {
            let joined = j["table"] == table;
            for on in j["on"].as_array_mut().into_iter().flatten() {
                if joined && let Some(pair) = on.as_object_mut() {
                    set_if(pair, "refColumn", from, to);
                }
                fix_key(on, "column");
            }
        }
    }
    // A column of the read's own table fills the field of its name in the schema the rows are converted into: that field
    // is the caller's contract, it keeps its name and the renamed column is read under it.
    // (A list of children has no `into`: its rows always fill the schema of its field.)
    let converted = o.get("into").is_some_and(Value::is_string) || !o.contains_key("type");
    let keep: Vec<(String, String)> = if own && converted {
        let named = |k: &str| {
            o.get("columnAs")
                .and_then(Value::as_object)
                .is_some_and(|m| m.contains_key(k))
        };
        o.get("columns")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|c| (*c == from || *c == format!("{table}.{from}")) && !named(c))
            .map(|c| (c.replace(from, to), from.to_string()))
            .collect()
    } else {
        vec![]
    };
    if let Some(c) = o.get_mut("columns").and_then(Value::as_array_mut) {
        c.iter_mut().for_each(fix);
    }
    if !keep.is_empty() {
        let aliases = o
            .entry("columnAs")
            .or_insert_with(|| Value::Object(Default::default()));
        if let Some(map) = aliases.as_object_mut() {
            for (column, field) in keep {
                map.insert(column, field.into());
            }
        }
    }
    rekey_aliases(o, |name| match name.split_once('.') {
        Some((t, c)) if t == table && c == from => Some(format!("{table}.{to}")),
        None if own && name == from => Some(to.to_string()),
        _ => None,
    });
    if let Some(c) = o.get_mut("orderBy") {
        fix(c);
    }
    each_sort_choice(o, fix);
    for key in ["thenBy", "where"] {
        for k in o
            .get_mut(key)
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            fix_key(k, "column");
        }
    }
    if own {
        for item in o
            .get_mut("values")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
            .filter_map(Value::as_object_mut)
        {
            set_if(item, "field", from, to);
        }
    }
}

/// The flow reads the fields of the rows an SQL step binds (`row.authors_name`): the paths and the texts follow the
/// rename of the field. A row is the bind of a step that gives one, its last row, or the item of a loop over its list.
fn follow_row_fields(steps: &mut Vec<Step>, rows: &[RowField]) {
    if rows.is_empty() {
        return;
    }
    let mut names: Vec<(String, String, String)> = rows
        .iter()
        .filter(|(_, list, ..)| !list)
        .map(|(n, _, old, new)| (n.clone(), old.clone(), new.clone()))
        .collect();
    rewrite(steps, |o| {
        if kind(o) != "forEach" {
            return;
        }
        let list = o
            .get("list")
            .and_then(|l| l.get("path"))
            .and_then(Value::as_str);
        let item = o.get("item").and_then(Value::as_str);
        if let (Some(list), Some(item)) = (list, item) {
            for (n, is_list, old, new) in rows {
                if *is_list && n == list {
                    names.push((item.into(), old.clone(), new.clone()));
                }
            }
        }
    });
    // One path or one text, with the old field name of a row replaced.
    let swap = |text: &str, in_text: bool| -> Option<String> {
        names.iter().find_map(|(row, old, new)| {
            let (a, b) = (format!("{row}.{old}"), format!("{row}.{new}"));
            if in_text {
                let (a, b) = (format!("{{{a}}}"), format!("{{{b}}}"));
                text.contains(&a).then(|| text.replace(&a, &b))
            } else if text == a {
                Some(b)
            } else {
                text.strip_prefix(&format!("{a}."))
                    .map(|rest| format!("{b}.{rest}"))
            }
        })
    };
    rewrite(steps, |o| {
        let key = match (o.get("kind").and_then(Value::as_str), kind(o)) {
            (Some("path"), _) => ("path", false),
            (Some("template"), _) => ("template", true),
            (_, "log") => ("message", true),
            _ => return,
        };
        // A text may hold several fields: swap until nothing changes.
        while let Some(new) = o
            .get(key.0)
            .and_then(Value::as_str)
            .and_then(|t| swap(t, key.1))
        {
            o.insert(key.0.into(), new.into());
        }
    });
}

/// The joins of an SQL step that cannot work any more, because the table or the column they stand on is gone, are removed
/// with the select columns and the sort keys that read them (and the joins that stood on those). A condition on the
/// dropped column stays: removing it would silently widen a query, the validation points at it instead. With no
/// `column`, the whole table is gone.
fn drop_from_joins(o: &mut serde_json::Map<String, Value>, table: &str, column: Option<&str>) {
    let own = o
        .get("table")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    // `table.column` of the dropped thing, or `column` of the own table when that is the dropped table.
    let is_gone = |name: &str, dead: &[String]| match name.split_once('.') {
        Some((t, c)) => {
            dead.iter().any(|d| d == t) || (t == table && column.is_none_or(|k| k == c))
        }
        None => own == table && column == Some(name),
    };
    let mut dead: Vec<String> = vec![];
    loop {
        let Some(joins) = o.get_mut("joins").and_then(Value::as_array_mut) else {
            return;
        };
        let Some(at) = joins.iter().position(|j| {
            let name = j["table"].as_str().unwrap_or_default();
            let on = || j["on"].as_array().into_iter().flatten();
            (name == table && (column.is_none() || on().any(|p| p["refColumn"].as_str() == column)))
                || on().any(|p| is_gone(p["column"].as_str().unwrap_or_default(), &dead))
        }) else {
            break;
        };
        let gone = joins.remove(at);
        dead.push(gone["table"].as_str().unwrap_or_default().to_string());
    }
    let qualified_gone = |v: &Value| {
        v.as_str().is_some_and(|name| {
            name.split_once('.').is_some_and(|(t, c)| {
                t != own
                    && (dead.iter().any(|d| d == t)
                        || (t == table && column.is_none_or(|k| k == c)))
            })
        })
    };
    if let Some(c) = o.get_mut("columns").and_then(Value::as_array_mut) {
        c.retain(|v| !qualified_gone(v));
    }
    if let Some(m) = o.get_mut("columnAs").and_then(Value::as_object_mut) {
        m.retain(|k, _| !qualified_gone(&Value::String(k.clone())));
        if m.is_empty() {
            o.remove("columnAs");
        }
    }
    if o.get("orderBy").is_some_and(qualified_gone) {
        o.insert("orderBy".into(), Value::Null);
    }
    if let Some(c) = o.get_mut("thenBy").and_then(Value::as_array_mut) {
        c.retain(|k| !qualified_gone(&k["column"]));
    }
    if let Some(c) = o
        .get_mut("orderFrom")
        .and_then(|from| from.get_mut("choices"))
        .and_then(Value::as_object_mut)
    {
        c.retain(|_, v| !qualified_gone(v));
    }
}

/// Runs [`drop_from_joins`] on the SQL steps of the service.
fn clean_joins(p: &mut Project, service: &str, table: &str, column: Option<&str>) {
    for steps in handlers(p, false, |n| n == service) {
        rewrite(steps, |o| {
            if kind(o) == "sql" {
                // A dropped table takes with it the aggregates and the children that read it.
                if column.is_none() {
                    each_read(o, &mut |read| {
                        for key in ["aggregates", "children"] {
                            if let Some(list) = read.get_mut(key).and_then(Value::as_array_mut) {
                                list.retain(|item| item["table"] != table);
                            }
                        }
                    });
                }
                each_read(o, &mut |read| drop_from_joins(read, table, column));
            }
        });
    }
}

/// Removes a column from the design and records the drop: the migration then drops it, with its data, from a database
/// that still has it. Its old names are dropped too (a database may still carry one), and so is everything of the table
/// that was built on the column.
pub fn drop_column(p: &mut Project, service: &str, table: &str, name: &str) {
    let Some(s) = p.services.iter_mut().find(|s| s.name == service) else {
        return;
    };
    for t in &mut s.tables {
        if t.name == table {
            let Some(at) = t.columns.iter().position(|c| c.name == name) else {
                return;
            };
            let gone = t.columns.remove(at);
            for old in gone.renamed_from.into_iter().chain([name.to_string()]) {
                if !t.dropped_columns.contains(&old) {
                    t.dropped_columns.push(old);
                }
            }
            t.uniques.retain(|u| !u.columns.iter().any(|c| c == name));
            t.indexes.retain(|i| !i.columns.iter().any(|c| c == name));
            // (the dropped column takes them along in the database: no need to list them as dropped)
            t.foreign_keys
                .retain(|f| !f.columns.iter().any(|c| c == name));
            if t.tenant_column.as_deref() == Some(name) {
                t.tenant_column = None;
            }
        }
    }
    // A foreign key pointing at the column cannot survive it.
    for t in &mut s.tables {
        t.foreign_keys
            .retain(|f| !(f.ref_table == table && f.ref_columns.iter().any(|c| c == name)));
    }
    clean_joins(p, service, table, Some(name));
}

/// Removes a table from the design and records the drop (its old names too), with the foreign keys that point at it.
pub fn drop_table(p: &mut Project, service: &str, table: &str) {
    let Some(s) = p.services.iter_mut().find(|s| s.name == service) else {
        return;
    };
    let Some(at) = s.tables.iter().position(|t| t.name == table) else {
        return;
    };
    let gone = s.tables.remove(at);
    for old in gone.renamed_from.into_iter().chain([table.to_string()]) {
        if !s.dropped_tables.contains(&old) {
            s.dropped_tables.push(old);
        }
    }
    for t in &mut s.tables {
        t.foreign_keys.retain(|f| f.ref_table != table);
    }
    clean_joins(p, service, table, None);
}

#[cfg(test)]
mod tests {
    use super::*;
    use sb_model::{Severity, sample};

    fn errors(p: &Project) -> usize {
        sb_codegen::diagnose(p)
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count()
    }

    /// How many places of the project hold exactly this name.
    fn mentions(p: &Project, name: &str) -> usize {
        serde_json::to_string(p)
            .unwrap()
            .matches(&format!("\"{name}\""))
            .count()
    }

    #[test]
    fn renaming_never_breaks_a_valid_project_and_leaves_no_old_name_behind() {
        for base in [sample::orders(), sample::showcase()] {
            assert_eq!(errors(&base), 0);

            // The steps of JWKS, TOTP, passkeys and the audit journal require schemas of these names: renaming one is a
            // validation error, by design (the Problems page says so).
            const RESERVED: [&str; 5] =
                ["Jwk", "Jwks", "TotpSetup", "PasskeyChallenge", "AuditEntry"];
            for m in base
                .messages
                .iter()
                .map(|m| m.name.clone())
                .filter(|m| !RESERVED.contains(&m.as_str()))
            {
                let mut p = base.clone();
                message(&mut p, &m, "Renamed");
                assert_eq!(mentions(&p, &m), 0, "message {m}");
                assert_eq!(errors(&p), 0, "message {m}");
            }
            // A field of the item of a workbook: the step that says which cell fills it follows.
            if base.messages.iter().any(|m| m.name == "RotaCell") {
                let mut p = base.clone();
                let item = p
                    .messages
                    .iter_mut()
                    .find(|m| m.name == "RotaCell")
                    .unwrap();
                item.fields
                    .iter_mut()
                    .find(|f| f.name == "post")
                    .unwrap()
                    .name = "held_post".into();
                assert!(errors(&p) > 0);
                message_field(&mut p, "RotaCell", "post", "held_post");
                assert_eq!(errors(&p), 0);
            }
            for t in base.topics.iter().map(|t| t.name.clone()) {
                let mut p = base.clone();
                topic(&mut p, &t, "renamed.topic");
                // (A dangling reference is a validation error, which is what is checked: a text may read like the old name without being one.)
                assert_eq!(errors(&p), 0, "topic {t}");
            }
            for s in base.services.iter().map(|s| s.name.clone()) {
                let mut p = base.clone();
                service(&mut p, &s, "Renamed");
                assert_eq!(errors(&p), 0, "service {s}");
            }
            for s in &base.services {
                for r in &s.rpcs {
                    let mut p = base.clone();
                    rpc(&mut p, &s.name, &r.name, "RenamedCall");
                    assert_eq!(errors(&p), 0, "rpc {}", r.name);
                }
                for t in &s.tables {
                    let mut p = base.clone();
                    table(&mut p, &s.name, &t.name, "renamed_table");
                    assert_eq!(errors(&p), 0, "table {}", t.name);
                }
            }
        }
    }

    #[test]
    fn renaming_follows_the_computed_fields_the_aggregates_and_the_children_of_a_read() {
        let base = sample::showcase();
        let tables = [
            "suppliers",
            "warehouses",
            "purchase_orders",
            "purchase_order_lines",
        ];
        // Every column of the tables the nested reads use: in a join, a computed field, an aggregate, a link to children.
        for t in base.services[0]
            .tables
            .iter()
            .filter(|t| tables.contains(&t.name.as_str()))
        {
            // (The tenant column is read from the variable of its name and a soft delete from `deleted_at`: renaming one
            // of them is refused by the validation, by design.)
            for c in t
                .columns
                .iter()
                .filter(|c| t.tenant_column.as_ref() != Some(&c.name) && c.name != "deleted_at")
            {
                let mut p = base.clone();
                column(&mut p, "Orders", &t.name, &c.name, "renamed_column");
                assert_eq!(
                    errors(&p),
                    0,
                    "{}.{}: {:?}",
                    t.name,
                    c.name,
                    sb_codegen::diagnose(&p)
                );
            }
        }
        let mut p = base.clone();
        column(
            &mut p,
            "Orders",
            "purchase_order_lines",
            "unit_price",
            "price",
        );
        column(
            &mut p,
            "Orders",
            "purchase_order_lines",
            "po_id",
            "order_id",
        );
        // (The table keeps the old name in its journal: the steps are what must not name it any more.)
        let json = serde_json::to_string(&p.services[0].routes).unwrap();
        assert!(!json.contains("unit_price"), "{json}");
        assert!(
            json.contains(r#"{"column":"po_id","refColumn":"order_id"}"#),
            "{json}"
        );
        // A table: the aggregates and the children that read it, and the columns written with its name.
        let mut p = base.clone();
        table(&mut p, "Orders", "purchase_order_lines", "po_lines");
        table(&mut p, "Orders", "purchase_orders", "orders_in");
        let json = serde_json::to_string(&p.services[0].routes).unwrap();
        assert!(!json.contains("\"purchase_order_lines\""), "{json}");
        assert!(!json.contains("\"purchase_order_lines."), "{json}");
        assert!(!json.contains("\"purchase_orders."), "{json}");
        assert_eq!(errors(&p), 0, "{:?}", sb_codegen::diagnose(&p));
        // A dropped table takes its aggregates and its children with it.
        let mut p = base.clone();
        drop_table(&mut p, "Orders", "purchase_order_lines");
        // (A step that reads the dropped table itself stays, for the validation to point at.)
        let list = p.services[0]
            .routes
            .iter()
            .find(|r| r.name == "list_purchase_orders")
            .unwrap();
        let json = serde_json::to_string(&list.steps).unwrap();
        assert!(!json.contains("purchase_order_lines"), "{json}");
    }

    #[test]
    fn renaming_a_service_or_a_topic_follows_its_domains() {
        let mut p = sb_model::sample::orders();
        p.domains = vec![sb_model::Domain {
            name: "Sales".into(),
            services: vec!["Orders".into()],
            topics: vec!["orders.created".into()],
        }];
        service(&mut p, "Orders", "Sales");
        topic(&mut p, "orders.created", "sales.created");
        assert_eq!(p.domains[0].services, ["Sales"]);
        assert_eq!(p.domains[0].topics, ["sales.created"]);
    }

    #[test]
    fn renaming_a_service_follows_its_rate_limit() {
        let mut p = sb_model::sample::orders();
        let from = p.services[0].name.clone();
        p.pods.traefik.rate_limits = vec![sb_model::ServiceRateLimit {
            service: from.clone(),
            average: 20,
            burst: 100,
        }];
        service(&mut p, &from, "Renamed");
        assert_eq!(p.pods.traefik.rate_limits[0].service, "Renamed");
    }

    #[test]
    fn renaming_a_service_follows_the_http_calls_sent_to_it() {
        let mut p = sample::showcase();
        let mailer = p
            .services
            .iter()
            .find(|s| s.kind == sb_model::ServiceKind::Mta);
        let mailer = mailer.unwrap().name.clone();
        let route = p.services[0]
            .routes
            .iter_mut()
            .find(|r| r.name == "create_payment_intent");
        let sb_model::Step::HttpCall { service: to, .. } = &mut route.unwrap().steps[0] else {
            panic!("an httpCall")
        };
        *to = Some(mailer.clone());
        service(&mut p, &mailer, "Postman");
        assert_eq!(
            p.services[0].http_services().get("STRIPE_API_URL"),
            Some(&"Postman")
        );
        assert_eq!(errors(&p), 0);
    }

    #[test]
    fn renaming_a_topic_follows_the_mail_failures_told_on_it() {
        let mut p = sample::showcase();
        let from = p.topics[0].name.clone();
        let mailer = p
            .services
            .iter()
            .position(|s| s.kind == sb_model::ServiceKind::Mta)
            .unwrap();
        p.services[mailer].mail_failure_topic = Some(from.clone());
        topic(&mut p, &from, "mail.failed");
        assert_eq!(
            p.services[mailer].mail_failure_topic.as_deref(),
            Some("mail.failed")
        );
    }

    #[test]
    fn a_text_that_reads_like_a_name_is_not_a_reference() {
        let mut p = sample::orders();
        let topic_name = p.topics[0].name.clone();
        let step = sb_model::Step::Log {
            id: "z1".into(),
            level: sb_model::LogLevel::Info,
            message: topic_name.clone(),
            metric: None,
        };
        p.services[0].rpcs[0].steps.push(step.clone());
        topic(&mut p, &topic_name, "renamed.topic");
        assert_eq!(p.services[0].rpcs[0].steps.last(), Some(&step));
    }

    #[test]
    fn renaming_a_column_is_recorded_and_followed_by_the_steps() {
        let mut p = sample::orders();
        column(&mut p, "Orders", "orders", "amount", "total");
        let c = &p.services[0].tables[0].columns[1];
        assert_eq!(
            (c.name.as_str(), c.renamed_from.clone()),
            ("total", vec!["amount".to_string()])
        );
        assert_eq!(errors(&p), 0);
        // A second rename extends the history; going back to a former name cuts it.
        column(&mut p, "Orders", "orders", "total", "sum");
        assert_eq!(
            p.services[0].tables[0].columns[1].renamed_from,
            ["amount", "total"]
        );
        column(&mut p, "Orders", "orders", "sum", "amount");
        assert!(p.services[0].tables[0].columns[1].renamed_from.is_empty());
        assert_eq!(errors(&p), 0);
    }

    #[test]
    fn renaming_a_table_follows_the_answer_of_its_primary_key() {
        let mut p = sample::showcase();
        let answers = |p: &mut Project, set: Option<&str>| -> Vec<String> {
            let mut routes = p.services[0].routes.iter_mut();
            let route = routes.find(|r| r.name == "create_note").unwrap();
            let mut found = vec![];
            for step in &mut route.steps {
                if let Step::Sql { on_conflict, .. } = step {
                    if let Some(name) = set {
                        on_conflict[0].constraint = name.into();
                    }
                    found.extend(on_conflict.iter().map(|a| a.constraint.clone()));
                }
            }
            found
        };
        let service = p.services[0].name.clone();
        assert_eq!(answers(&mut p, Some("notes_pkey")), ["notes_pkey"]);
        table(&mut p, &service, "notes", "memos");
        assert_eq!(answers(&mut p, None), ["memos_pkey"]);
        assert_eq!(errors(&p), 0);
    }

    #[test]
    fn renaming_a_table_is_recorded() {
        let mut p = sample::orders();
        table(&mut p, "Orders", "orders", "purchases");
        assert_eq!(p.services[0].tables[0].renamed_from, ["orders"]);
        assert_eq!(errors(&p), 0);
    }

    #[test]
    fn dropping_is_recorded_with_the_old_names_and_cleans_what_leaned_on_it() {
        let mut p = sample::orders();
        column(&mut p, "Orders", "orders", "amount", "total");
        p.services[0].tables[0].indexes.push(sb_model::Index {
            name: "orders_total_idx".into(),
            columns: vec!["total".into()],
            unique: false,
        });
        // The steps that still read the column are what the validation then points at.
        drop_column(&mut p, "Orders", "orders", "total");
        let t = &p.services[0].tables[0];
        assert_eq!(t.dropped_columns, ["amount", "total"]);
        assert!(t.indexes.is_empty() && t.column("total").is_none());
        let mut p = sample::orders();
        drop_table(&mut p, "Orders", "orders");
        assert_eq!(p.services[0].dropped_tables, ["orders"]);
        assert!(p.services[0].tables.is_empty());
    }

    /// The `list_posts` route of the showcase reads posts with their author's name through a join.
    fn posts_step(p: &Project) -> serde_json::Value {
        let route = p.services[0]
            .routes
            .iter()
            .find(|r| r.name == "list_posts")
            .expect("add_sql_reads");
        serde_json::to_value(
            route
                .steps
                .iter()
                .find(|s| matches!(s, Step::Sql { .. }))
                .unwrap(),
        )
        .unwrap()
    }

    fn has(list: &serde_json::Value, name: &str) -> bool {
        list.as_array().unwrap().iter().any(|v| v == name)
    }

    #[test]
    fn an_aliased_column_keeps_its_field_when_the_column_is_renamed() {
        let mut p = sample::showcase();
        for r in &mut p.services[0].routes {
            for s in &mut r.steps {
                if let Step::Sql { column_as, .. } = s
                    && r.name == "list_posts"
                {
                    column_as.insert("authors.name".into(), "authors_name".into());
                }
            }
        }
        column(&mut p, "Orders", "authors", "name", "full_name");
        let step = posts_step(&p);
        assert_eq!(step["columnAs"]["authors.full_name"], "authors_name");
        assert!(step["columnAs"].get("authors.name").is_none());
        let item = p.messages.iter().find(|m| m.name == "PostItem").unwrap();
        assert!(item.fields.iter().any(|f| f.name == "authors_name"));
        drop_column(&mut p, "Orders", "authors", "full_name");
        assert!(posts_step(&p).get("columnAs").is_none());
    }

    #[test]
    fn renaming_a_joined_column_follows_the_joins_the_row_fields_and_the_flow() {
        let mut p = sample::showcase();
        // A flow that reads the row fields of the join in a text.
        let route = p.services[0]
            .routes
            .iter_mut()
            .find(|r| r.name == "list_posts")
            .unwrap();
        route.steps.insert(
            5,
            Step::Log {
                id: "z9".into(),
                level: sb_model::LogLevel::Info,
                message: "last by {last.authors_name}".into(),
                metric: None,
            },
        );
        assert_eq!(errors(&p), 0, "{:?}", sb_codegen::diagnose(&p));
        column(&mut p, "Orders", "authors", "name", "full_name");
        assert!(has(&posts_step(&p)["columns"], "authors.full_name"));
        let item = p.messages.iter().find(|m| m.name == "PostItem").unwrap();
        assert!(item.fields.iter().any(|f| f.name == "authors_full_name"));
        assert!(
            serde_json::to_string(&p)
                .unwrap()
                .contains("{last.authors_full_name}")
        );
        assert_eq!(mentions(&p, "authors.name"), 0);
        assert_eq!(errors(&p), 0, "{:?}", sb_codegen::diagnose(&p));

        // The column the join stands on, on both sides.
        column(&mut p, "Orders", "authors", "author_id", "id");
        column(&mut p, "Orders", "posts", "author_id", "writer_id");
        let on = &posts_step(&p)["joins"][0]["on"][0];
        assert_eq!(
            (on["refColumn"].as_str(), on["column"].as_str()),
            (Some("id"), Some("writer_id"))
        );
        assert_eq!(errors(&p), 0, "{:?}", sb_codegen::diagnose(&p));
    }

    #[test]
    fn a_renamed_table_keeps_the_row_fields_of_its_join_and_a_column_rename_then_follows_the_alias()
    {
        let mut p = sample::showcase();
        table(&mut p, "Orders", "authors", "writers");
        assert_eq!(posts_step(&p)["joins"][0]["alias"], "authors");
        column(&mut p, "Orders", "writers", "name", "full_name");
        let item = p.messages.iter().find(|m| m.name == "PostItem").unwrap();
        assert!(item.fields.iter().any(|f| f.name == "authors_full_name"));
        assert_eq!(errors(&p), 0, "{:?}", sb_codegen::diagnose(&p));
    }

    #[test]
    fn the_sorts_a_request_picks_among_follow_a_rename_and_a_drop() {
        let mut p = sample::showcase();
        for s in p.services[0].routes.iter_mut().flat_map(|r| &mut r.steps) {
            if let Step::Sql {
                table,
                many: true,
                order_from,
                ..
            } = s
                && table == "posts"
            {
                let choices = [("by_title", "title"), ("by_author", "authors.name")];
                *order_from = Some(sb_model::SqlOrderFrom {
                    key: sb_model::Expr::Path {
                        path: "input.search".into(),
                    },
                    choices: choices.map(|(k, v)| (k.into(), v.into())).into(),
                    descending: None,
                });
            }
        }
        let sorts = |p: &Project| posts_step(p)["orderFrom"]["choices"].clone();
        column(&mut p, "Orders", "posts", "title", "heading");
        column(&mut p, "Orders", "authors", "name", "full_name");
        table(&mut p, "Orders", "authors", "writers");
        assert_eq!(
            sorts(&p),
            serde_json::json!({"by_title": "heading", "by_author": "writers.full_name"})
        );
        drop_column(&mut p, "Orders", "writers", "full_name");
        assert_eq!(sorts(&p), serde_json::json!({"by_title": "heading"}));
    }

    #[test]
    fn dropping_a_joined_column_or_table_cleans_the_joins() {
        let mut p = sample::showcase();
        drop_column(&mut p, "Orders", "authors", "name");
        let step = posts_step(&p);
        assert!(!has(&step["columns"], "authors.name"));
        assert_eq!(step["joins"].as_array().unwrap().len(), 1);

        // The column the join stands on: the join goes, with what read it.
        let mut p = sample::showcase();
        drop_column(&mut p, "Orders", "authors", "author_id");
        let step = posts_step(&p);
        assert!(step.get("joins").is_none());
        assert!(!has(&step["columns"], "authors.name"));

        let mut p = sample::showcase();
        drop_table(&mut p, "Orders", "authors");
        assert!(posts_step(&p).get("joins").is_none());
        assert_eq!(mentions(&p, "authors.name"), 0);
    }
}
