//! The rows of a select that are more than flat columns: fields nested in a schema, values the database computes,
//! aggregates over another table (a correlated subquery in the same statement), and lists of children (one more
//! statement for the whole page, whatever the number of rows, then each row is handed its own). Also the `aggregate`
//! step: measures, groups and dictionaries.
//!
//! The rule of every table read here (its tenant, its soft delete) is written into the statement, as for the table of
//! the step.

use sb_model::sqlshape::{
    SqlLeaf, SqlNode, SqlRead, SqlResolver, SqlSource, SqlTyped, SqlTyper, aggregate_resolver,
    aggregate_type, nested_anchor,
};
use sb_model::typing::{Scope, TypeRef};
use sb_model::{
    CmpOp, Column, ColumnType, Expr, Field, FieldType, Message, Project, Service, SqlAggFunc,
    SqlAggregate, SqlExpr, SqlJoin, SqlJoinKind, Step, Table,
};

use super::{
    column_type_ref, lower_bound, placeholder, quoted, sql_bind, sql_const_name, where_condition,
};
use crate::CodegenError;
use crate::expr::lower;
use crate::writer::Code;

/// What every piece of a statement is written from.
pub(super) struct Ctx<'a> {
    pub project: &'a Project,
    pub service: &'a Service,
    pub scope: &'a Scope,
}

fn internal(msg: impl Into<String>) -> CodegenError {
    CodegenError::Internal(msg.into())
}

/// The PostgreSQL type, as written in a cast.
fn sql_type(ty: ColumnType) -> String {
    ty.sql().to_lowercase()
}

fn qualified(table: &str, column: &Column) -> String {
    format!("{}.{}", quoted(table), quoted(&column.name))
}

fn cmp_sql(op: CmpOp) -> &'static str {
    match op {
        CmpOp::Eq => "=",
        CmpOp::Ne => "<>",
        CmpOp::Gt => ">",
        CmpOp::Ge => ">=",
        CmpOp::Lt => "<",
        CmpOp::Le => "<=",
    }
}

/// A typed expression as SQL. The values of the flow join `binds`, each cast to its type so that the database never
/// has to guess it.
fn render(ctx: &Ctx, t: &SqlTyped, binds: &mut Vec<String>) -> Result<String, CodegenError> {
    let list = |parts: &[SqlTyped], sep: &str, binds: &mut Vec<String>| {
        parts
            .iter()
            .map(|p| render(ctx, p, binds))
            .collect::<Result<Vec<_>, _>>()
            .map(|sql| sql.join(sep))
    };
    Ok(match &t.node {
        SqlNode::Column { table, column } => qualified(&table.name, column),
        SqlNode::Now => "now()".to_string(),
        SqlNode::Value { value, flow } => {
            binds.push(lower_bound(ctx.project, ctx.scope, value, flow)?);
            format!("${}::{}", binds.len(), sql_type(t.ty.ty))
        }
        SqlNode::Arith { op, left, right } => format!(
            "({} {} {})",
            render(ctx, left, binds)?,
            op.sql(),
            render(ctx, right, binds)?
        ),
        SqlNode::Compare { op, left, right } => format!(
            "({} {} {})",
            render(ctx, left, binds)?,
            cmp_sql(*op),
            render(ctx, right, binds)?
        ),
        SqlNode::And(parts) => format!("({})", list(parts, " AND ", binds)?),
        SqlNode::Or(parts) => format!("({})", list(parts, " OR ", binds)?),
        SqlNode::Not(inner) => format!("(NOT {})", render(ctx, inner, binds)?),
        SqlNode::IsNull(inner) => format!("({} IS NULL)", render(ctx, inner, binds)?),
        SqlNode::Case { cases, otherwise } => {
            let mut sql = "CASE".to_string();
            for (when, then) in cases {
                sql.push_str(&format!(
                    " WHEN {} THEN {}",
                    render(ctx, when, binds)?,
                    render(ctx, then, binds)?
                ));
            }
            sql.push_str(&format!(" ELSE {} END", render(ctx, otherwise, binds)?));
            sql
        }
        SqlNode::Coalesce(parts) => format!("COALESCE({})", list(parts, ", ", binds)?),
        SqlNode::Bucket {
            expr,
            unit,
            time_zone,
        } => format!(
            "to_char(date_trunc('{}', {} AT TIME ZONE '{}'), 'YYYY-MM-DD')",
            unit.sql(),
            render(ctx, expr, binds)?,
            time_zone.replace('\'', "''")
        ),
    })
}

/// A timestamp as the statement gives it back: RFC 3339 text in UTC, whatever the time zone of the session. To the
/// millisecond, or `whole`, to the microsecond PostgreSQL keeps.
pub(super) fn timestamp_text(sql: &str, whole: bool) -> String {
    let fraction = if whole { "US" } else { "MS" };
    format!("to_char({sql} AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.{fraction}\"Z\"')")
}

/// A value as the statement gives it back: of exactly the type the row is read with (a timestamp as RFC 3339 text in
/// UTC, a uuid and a JSON document as text, a number cast to its type whatever the arithmetic made of it).
fn output(sql: &str, ty: ColumnType) -> String {
    match ty {
        ColumnType::Timestamp => timestamp_text(sql, false),
        ColumnType::Uuid | ColumnType::Jsonb => format!("({sql})::text"),
        // A text is one already, whatever made it.
        ColumnType::String => sql.to_string(),
        other => format!("({sql})::{}", sql_type(other)),
    }
}

/// What a table adds to every statement that reads it: its tenant, and its deleted rows kept out.
fn rules(ctx: &Ctx, t: &Table, binds: &mut Vec<String>) -> Result<Vec<String>, CodegenError> {
    let mut out = Vec::new();
    if let Some(tenant) = &t.tenant_column {
        let tc = t
            .column(tenant)
            .ok_or_else(|| internal(format!("`{}` has no column `{tenant}`", t.name)))?;
        binds.push(lower(
            ctx.project,
            ctx.scope,
            &Expr::Path {
                path: tenant.clone(),
            },
            &column_type_ref(tc),
        )?);
        out.push(format!(
            "{} = {}",
            qualified(&t.name, tc),
            placeholder(binds.len(), tc)
        ));
    }
    if t.soft_delete {
        out.push(format!(
            "{}.{} IS NULL",
            quoted(&t.name),
            quoted(sb_model::DELETED_AT)
        ));
    }
    Ok(out)
}

fn table<'a>(ctx: &Ctx<'a>, name: &str) -> Result<&'a Table, CodegenError> {
    ctx.service
        .table(name)
        .ok_or_else(|| internal(format!("unknown table `{name}`")))
}

/// `"table" LEFT JOIN "other" ON ...`: the rule of each joined table is in its `ON`, so that a left join stays one.
fn from_clause(
    ctx: &Ctx,
    base: &str,
    joins: &[SqlJoin],
    binds: &mut Vec<String>,
) -> Result<String, CodegenError> {
    let mut from = quoted(base);
    for j in joins {
        let jt = table(ctx, &j.table)?;
        let mut on = Vec::new();
        for pair in &j.on {
            let (lt, lc, _) = ctx
                .service
                .sql_column(base, joins, &pair.column)
                .ok_or_else(|| {
                    internal(format!("`{}` is not a column of the query", pair.column))
                })?;
            let rc = jt.column(&pair.ref_column).ok_or_else(|| {
                internal(format!("`{}` has no column `{}`", j.table, pair.ref_column))
            })?;
            on.push(format!(
                "{} = {}",
                qualified(&lt.name, lc),
                qualified(&jt.name, rc)
            ));
        }
        on.extend(rules(ctx, jt, binds)?);
        from.push_str(&format!(
            " {} {} ON {}",
            match j.kind {
                SqlJoinKind::Inner => "INNER JOIN",
                SqlJoinKind::Left => "LEFT JOIN",
            },
            quoted(&jt.name),
            on.join(" AND ")
        ));
    }
    Ok(from)
}

/// An aggregate over `expr`, on the rows `filter` keeps. A sum over no row is 0.
fn measure_sql(func: SqlAggFunc, expr: Option<&str>, filter: Option<&str>) -> String {
    let filter = filter
        .map(|f| format!(" FILTER (WHERE {f})"))
        .unwrap_or_default();
    match (func, expr) {
        (SqlAggFunc::Count, _) => format!("count(*){filter}"),
        (SqlAggFunc::CountDistinct, Some(e)) => format!("count(DISTINCT {e}){filter}"),
        (SqlAggFunc::Sum, Some(e)) => format!("COALESCE(sum({e}){filter}, 0)"),
        (f, e) => format!("{}({}){filter}", f.sql(), e.unwrap_or("*")),
    }
}

/// The measure of an aggregate, typed over the columns `resolve` knows: its SQL, cast to its type.
fn typed_measure<'x>(
    ctx: &Ctx,
    resolve: &SqlResolver<'x>,
    func: SqlAggFunc,
    expr: Option<&'x SqlExpr>,
    filter: Option<&'x SqlExpr>,
    binds: &mut Vec<String>,
) -> Result<(String, ColumnType), CodegenError> {
    let typer = SqlTyper {
        project: ctx.project,
        scope: ctx.scope,
        resolve,
    };
    let of = expr
        .map(|e| typer.typed(e, None))
        .transpose()
        .map_err(CodegenError::Internal)?;
    let kept = filter
        .map(|f| typer.boolean(f))
        .transpose()
        .map_err(CodegenError::Internal)?;
    let ty = aggregate_type(func, of.as_ref().map(|t| t.ty)).map_err(CodegenError::Internal)?;
    let of = of.map(|t| render(ctx, &t, binds)).transpose()?;
    let kept = kept.map(|t| render(ctx, &t, binds)).transpose()?;
    Ok((measure_sql(func, of.as_deref(), kept.as_deref()), ty.ty))
}

/// The `filter` of a step as a condition of its `WHERE`. A computed field or an aggregate it names is written out again
/// there (a `WHERE` cannot use an alias), so that the count and the page see the same rows.
pub(super) fn row_filter(
    ctx: &Ctx,
    read: &SqlRead,
    filter: &SqlExpr,
    binds: &mut Vec<String>,
) -> Result<String, CodegenError> {
    let fields = ctx.service.sql_filter_fields(ctx.project, ctx.scope, read);
    let resolve = ctx.service.sql_filter_resolver(read, &fields);
    let typed = SqlTyper {
        project: ctx.project,
        scope: ctx.scope,
        resolve: &*resolve,
    }
    .boolean(filter)
    .map_err(CodegenError::Internal)?;
    let mut sql = render(ctx, &typed, binds)?;
    for column in &fields.columns {
        let marker = qualified(&fields.name, column);
        if !sql.contains(&marker) {
            continue;
        }
        let value = if let Some(c) = read.computed.iter().find(|c| c.field == column.name) {
            let resolve = ctx.service.sql_resolver(read);
            let typed = SqlTyper {
                project: ctx.project,
                scope: ctx.scope,
                resolve: &*resolve,
            }
            .typed(&c.expr, None)
            .map_err(CodegenError::Internal)?;
            render(ctx, &typed, binds)?
        } else {
            let a = read
                .aggregates
                .iter()
                .find(|a| a.field == column.name)
                .ok_or_else(|| internal(format!("unknown field `{}`", column.name)))?;
            row_aggregate(ctx, read, a, binds)?.0
        };
        sql = sql.replace(&marker, &format!("({value})::{}", sql_type(column.ty)));
    }
    Ok(sql)
}

/// An aggregate per row: a subquery over the rows of its table that point to the row, and its type.
fn row_aggregate(
    ctx: &Ctx,
    read: &SqlRead,
    a: &SqlAggregate,
    binds: &mut Vec<String>,
) -> Result<(String, ColumnType), CodegenError> {
    let t = table(ctx, &a.table)?;
    let mut conds = Vec::new();
    for on in &a.on {
        let (pt, pc, _) = ctx
            .service
            .sql_column(read.table, read.joins, &on.column)
            .ok_or_else(|| internal(format!("`{}` is not a column of the query", on.column)))?;
        let rc = t
            .column(&on.ref_column)
            .ok_or_else(|| internal(format!("`{}` has no column `{}`", a.table, on.ref_column)))?;
        conds.push(format!(
            "{} = {}",
            qualified(&t.name, rc),
            qualified(&pt.name, pc)
        ));
    }
    conds.extend(rules(ctx, t, binds)?);
    let resolve = |name: &str| {
        ctx.service
            .sql_column(&a.table, &[], name)
            .ok_or_else(|| internal(format!("`{name}` is not a column of `{}`", a.table)))
    };
    for cond in &a.conditions {
        conds.push(where_condition(
            ctx.project,
            ctx.scope,
            cond,
            &resolve,
            &|owner, column| qualified(owner, column),
            binds,
        )?);
    }
    let (measure, ty) = typed_measure(
        ctx,
        &*aggregate_resolver(ctx.service, a),
        a.func,
        a.expr.as_ref(),
        a.filter.as_ref(),
        binds,
    )?;
    let sql = format!(
        "(SELECT {measure} FROM {} WHERE {})",
        quoted(&t.name),
        conds.join(" AND ")
    );
    Ok((sql, ty))
}

/// The field of a schema at a path (`supplier.code`).
fn field_at<'p>(project: &'p Project, msg: &'p Message, path: &str) -> Option<&'p Field> {
    let (first, rest) = match path.split_once('.') {
        Some((first, rest)) => (first, Some(rest)),
        None => (path, None),
    };
    let field = msg.field(first)?;
    match (rest, &field.ty) {
        (None, _) => Some(field),
        (Some(rest), FieldType::Message { name }) => {
            field_at(project, project.message(name)?, rest)
        }
        _ => None,
    }
}

/// The elements of a `jsonb` array as an array of the database: what a list of plain values is read from. Anything
/// that is not an array (a null, an object) is an empty list.
fn json_list(column: &str, item: &FieldType) -> String {
    let ty = match item {
        FieldType::Bool => "boolean",
        FieldType::Int32 => "integer",
        FieldType::Int64 => "bigint",
        FieldType::Float => "real",
        FieldType::Double => "double precision",
        _ => "text",
    };
    format!(
        "CASE WHEN jsonb_typeof({column}) = 'array' THEN ARRAY(SELECT jsonb_array_elements_text({column}))::{ty}[] ELSE '{{}}'::{ty}[] END"
    )
}

/// How the key of a list of children is read and bound: its Rust type, and how the column is written in a select.
fn key_of(table: &str, column: &Column) -> (&'static str, String) {
    let name = qualified(table, column);
    match column.ty {
        ColumnType::Int32 => ("i32", name),
        ColumnType::Int64 => ("i64", name),
        ColumnType::Uuid => ("String", format!("{name}::text")),
        _ => ("String", name),
    }
}

/// The flags that say whether an optional nested object is there: the left-joined table that gives its columns matched.
fn presence_flags(
    ctx: &Ctx,
    read: &SqlRead,
    leaves: &[SqlLeaf],
    msg: &Message,
    prefix: &str,
    depth: usize,
    out: &mut Vec<String>,
) -> Result<(), CodegenError> {
    for f in &msg.fields {
        let FieldType::Message { name } = &f.ty else {
            continue;
        };
        let sub = format!("{prefix}{}.", f.name);
        if f.repeated || depth > 8 || !leaves.iter().any(|l| l.path.starts_with(&sub)) {
            continue;
        }
        if f.optional
            && let Some(join) = nested_anchor(read, leaves, &sub)
        {
            let jt = table(ctx, &join.table)?;
            let key = join
                .on
                .first()
                .and_then(|on| jt.column(&on.ref_column))
                .ok_or_else(|| {
                    internal(format!("the join of `{}` matches no column", join.table))
                })?;
            out.push(format!(
                "({} IS NOT NULL) AS {}",
                qualified(&jt.name, key),
                quoted(&format!("{sub}__present"))
            ));
        }
        if let Some(inner) = ctx.project.message(name) {
            presence_flags(ctx, read, leaves, inner, &sub, depth + 1, out)?;
        }
    }
    Ok(())
}

/// Everything a statement selects to fill `msg`: each value under the path of its field, the flags of the optional
/// nested objects, and the key each list of children is matched on. `in_cursor` tells the columns a cursor compares.
pub(super) fn select_list(
    ctx: &Ctx,
    read: &SqlRead,
    msg: &Message,
    qual: &dyn Fn(&str, &Column) -> String,
    in_cursor: &dyn Fn(&str, &Column) -> bool,
    binds: &mut Vec<String>,
) -> Result<Vec<String>, CodegenError> {
    let whole = |table: &str, column: &Column| {
        column.ty == ColumnType::Timestamp && in_cursor(table, column)
    };
    let leaves = ctx.service.sql_leaves(read);
    let resolve = ctx.service.sql_resolver(read);
    let mut out = Vec::new();
    for leaf in &leaves {
        let alias = quoted(&leaf.path);
        let sql = match leaf.source {
            SqlSource::Column { table, column, .. } => {
                let name = qual(&table.name, column);
                match field_at(ctx.project, msg, &leaf.path) {
                    Some(f) if f.repeated && column.ty == ColumnType::Jsonb => {
                        json_list(&name, &f.ty)
                    }
                    _ if whole(&table.name, column) => timestamp_text(&name, true),
                    _ if column.ty.is_text_cast() => output(&name, column.ty),
                    _ => name,
                }
            }
            SqlSource::Computed(c) => {
                let typed = SqlTyper {
                    project: ctx.project,
                    scope: ctx.scope,
                    resolve: &*resolve,
                }
                .typed(&c.expr, None)
                .map_err(CodegenError::Internal)?;
                let sql = render(ctx, &typed, binds)?;
                match &typed.node {
                    SqlNode::Column { table, column } if whole(&table.name, column) => {
                        timestamp_text(&sql, true)
                    }
                    _ => output(&sql, typed.ty.ty),
                }
            }
            SqlSource::Aggregate(a) => {
                let (sql, ty) = row_aggregate(ctx, read, a, binds)?;
                output(&sql, ty)
            }
        };
        out.push(format!("{sql} AS {alias}"));
    }
    presence_flags(ctx, read, &leaves, msg, "", 0, &mut out)?;
    for (i, child) in read.children.iter().enumerate() {
        let on = child
            .on
            .first()
            .ok_or_else(|| internal("a child needs the column that ties it to its parent"))?;
        let (pt, pc, _) = ctx
            .service
            .sql_column(read.table, read.joins, &on.column)
            .ok_or_else(|| internal(format!("`{}` is not a column of the query", on.column)))?;
        let key = match pc.ty {
            ColumnType::Uuid => format!("{}::text", qual(&pt.name, pc)),
            _ => qual(&pt.name, pc),
        };
        out.push(format!("{key} AS \"__key_{i}\""));
    }
    Ok(out)
}

/// The struct literal that fills `msg` from `row`. `maps[i]` holds the rows of the i-th list of children, by key.
fn row_literal(
    ctx: &Ctx,
    read: &SqlRead,
    leaves: &[SqlLeaf],
    msg: &Message,
    prefix: &str,
    maps: &[String],
) -> Result<String, CodegenError> {
    let mut out = format!("pb::{} {{\n", msg.name);
    for f in &msg.fields {
        let fp = format!("{prefix}{}", f.name);
        let value = match (&f.ty, f.repeated) {
            (FieldType::Message { name }, false) => {
                let sub = format!("{fp}.");
                let inner = ctx
                    .project
                    .message(name)
                    .ok_or_else(|| internal(format!("unknown message `{name}`")))?;
                let lit = row_literal(ctx, read, leaves, inner, &sub, maps)?;
                if f.optional && nested_anchor(read, leaves, &sub).is_some() {
                    format!(
                        "if row.try_get::<bool, _>({:?})? {{ Some({lit}) }} else {{ None }}",
                        format!("{sub}__present")
                    )
                } else {
                    format!("Some({lit})")
                }
            }
            (FieldType::Message { .. }, true) => {
                let i = read
                    .children
                    .iter()
                    .position(|c| c.field == fp)
                    .ok_or_else(|| internal(format!("no child fills `{fp}`")))?;
                let on = &read.children[i].on[0];
                let (pt, pc, _) = ctx
                    .service
                    .sql_column(read.table, read.joins, &on.column)
                    .ok_or_else(|| {
                        internal(format!("`{}` is not a column of the query", on.column))
                    })?;
                let (key, _) = key_of(&pt.name, pc);
                format!(
                    "match row.try_get::<Option<{key}>, _>(\"__key_{i}\")? {{ Some(key) => {}.get(&key).cloned().unwrap_or_default(), None => Vec::new() }}",
                    maps[i]
                )
            }
            _ => format!("row.try_get({fp:?})?"),
        };
        out.push_str(&format!("    {}: {value},\n", f.name));
    }
    out.push_str("    ..Default::default()\n}");
    Ok(out)
}

/// Reads every list of children of the rows in `rows`: one statement per list for all the rows together, then a map
/// from the key of a parent to its children. Returns the name of each map, in the order of `read.children`.
/// `single` says that `rows` is exactly one row: its key is then compared with `=`, a statement whose plan PostgreSQL
/// keeps, which it does not do for `= ANY` over joins.
#[allow(clippy::too_many_arguments)]
fn children(
    c: &mut Code,
    ctx: &Ctx,
    read: &SqlRead,
    msg: &Message,
    rows: &str,
    name: &str,
    id: &str,
    single: bool,
) -> Result<Vec<String>, CodegenError> {
    let mut maps = Vec::new();
    for (i, child) in read.children.iter().enumerate() {
        let item = match field_at(ctx.project, msg, &child.field).map(|f| &f.ty) {
            Some(FieldType::Message { name }) => ctx.project.message(name),
            _ => None,
        }
        .ok_or_else(|| internal(format!("`{}` is not a list of a schema", child.field)))?;
        let ct = table(ctx, &child.table)?;
        let on = child
            .on
            .first()
            .ok_or_else(|| internal("a child needs the column that ties it to its parent"))?;
        let (pt, pc, _) = ctx
            .service
            .sql_column(read.table, read.joins, &on.column)
            .ok_or_else(|| internal(format!("`{}` is not a column of the query", on.column)))?;
        let cc = ct.column(&on.ref_column).ok_or_else(|| {
            internal(format!(
                "`{}` has no column `{}`",
                child.table, on.ref_column
            ))
        })?;
        let (key, _) = key_of(&pt.name, pc);
        let (_, parent_key) = key_of(&ct.name, cc);
        let base = format!("{name}_{}", child.field.replace('.', "_"));
        let cread = child.read();

        // The key of the single row, or those of the whole page, are the first parameter; the rest follows as in any
        // select.
        let mut binds = vec![match (single, key) {
            (false, _) => format!("{base}_keys.clone()"),
            (true, "String") => format!("{base}_keys[0].clone()"),
            (true, _) => format!("{base}_keys[0]"),
        }];
        let from = from_clause(ctx, &child.table, &child.joins, &mut binds)?;
        let column = qualified(&ct.name, cc);
        // A limit holds for each parent: with several, the rows are read once per key, in a lateral subquery.
        let per_key = child.limit.filter(|_| !single);
        let mut conds = vec![if single {
            format!("{column} = {}", super::placeholder(1, cc))
        } else if per_key.is_some() {
            format!(r#"{column} = "__keys"."key""#)
        } else {
            format!("{column} = ANY($1::{}[])", sql_type(cc.ty))
        }];
        conds.extend(rules(ctx, ct, &mut binds)?);
        let resolve = |name: &str| {
            ctx.service
                .sql_column(&child.table, &child.joins, name)
                .ok_or_else(|| internal(format!("`{name}` is not a column of the query")))
        };
        let qual = |owner: &str, column: &Column| qualified(owner, column);
        for cond in &child.conditions {
            conds.push(where_condition(
                ctx.project,
                ctx.scope,
                cond,
                &resolve,
                &qual,
                &mut binds,
            )?);
        }
        let mut list = select_list(ctx, &cread, item, &qual, &|_, _| false, &mut binds)?;
        list.push(format!("{parent_key} AS \"__parent\""));
        let mut sql = format!(
            "SELECT {} FROM {from} WHERE {}",
            list.join(", "),
            conds.join(" AND ")
        );
        let sort: Vec<(&str, bool)> = child
            .order_by
            .iter()
            .map(|o| (o.as_str(), child.descending))
            .chain(
                child
                    .then_by
                    .iter()
                    .map(|k| (k.column.as_str(), k.descending)),
            )
            .collect();
        if !sort.is_empty() {
            let keys = sort
                .iter()
                .map(|(column, desc)| {
                    let (kt, kc, _) = resolve(column)?;
                    Ok(format!(
                        "{}{}",
                        qualified(&kt.name, kc),
                        if *desc { " DESC" } else { "" }
                    ))
                })
                .collect::<Result<Vec<_>, CodegenError>>()?;
            sql.push_str(&format!(" ORDER BY {}", keys.join(", ")));
        }
        if let Some(n) = child.limit {
            sql.push_str(&format!(" LIMIT {n}"));
        }
        if per_key.is_some() {
            sql = format!(
                r#"SELECT "__children".* FROM (SELECT DISTINCT unnest($1::{}[]) AS "key") AS "__keys" CROSS JOIN LATERAL ({sql}) AS "__children""#,
                sql_type(cc.ty)
            );
        }
        let reference = c.sql_ref(
            &sql_const_name("select", &child.table, &format!("{id}_{}", child.field)),
            &sql,
        );
        let mut query = format!("sqlx::query({reference})");
        for b in &binds {
            query.push_str(&format!(".bind({})", sql_bind(b)));
        }

        let of = if single {
            "of the row"
        } else {
            "of the whole page, in one query"
        };
        c.line(format!(
            "// {}: the rows of `{}` {of}",
            child.field, child.table
        ));
        c.line(format!(
            "let {base}_keys: Vec<{key}> = {rows}.iter().map(|row| row.try_get::<Option<{key}>, _>(\"__key_{i}\")).collect::<Result<Vec<_>, _>>()?.into_iter().flatten().collect();"
        ));
        c.line(format!(
            "let {base}_rows = if {base}_keys.is_empty() {{ Vec::new() }} else {{ {query}.fetch_all(&mut *tx).await? }};"
        ));
        let inner = children(
            c,
            ctx,
            &cread,
            item,
            &format!("{base}_rows"),
            &base,
            id,
            false,
        )?;
        let leaves = ctx.service.sql_leaves(&cread);
        let lit = row_literal(ctx, &cread, &leaves, item, "", &inner)?;
        c.line(format!(
            "let mut {base}: std::collections::HashMap<{key}, Vec<pb::{}>> = std::collections::HashMap::new();",
            item.name
        ));
        c.open(format!("for row in &{base}_rows"));
        c.line(format!("let item = {lit};"));
        c.line(format!(
            "{base}.entry(row.try_get::<{key}, _>(\"__parent\")?).or_default().push(item);"
        ));
        c.close();
        maps.push(base);
    }
    Ok(maps)
}

/// What a select that fills a schema binds, besides its rows.
pub(super) struct Page<'a> {
    pub many: bool,
    pub more_bind: Option<&'a str>,
    pub last_bind: Option<&'a str>,
    /// The expression of the error when one row was expected and none came back.
    pub missing: &'a str,
    /// What follows the `.await` of the statement: `?`, or the answers to the constraints it may break.
    pub ran: &'a str,
}

/// Runs `query` and converts its rows into `msg`, bound to `var`: the rows first, then their lists of children, then
/// each row with its nested fields and its own children.
#[allow(clippy::too_many_arguments)]
pub(super) fn materialize(
    c: &mut Code,
    ctx: &Ctx,
    read: &SqlRead,
    msg: &Message,
    var: &str,
    id: &str,
    query: &str,
    page: &Page,
) -> Result<(), CodegenError> {
    let ty = format!("pb::{}", msg.name);
    let rows = format!("{var}_sql_rows");
    let ran = page.ran;
    if page.many {
        if let Some(more) = page.more_bind {
            // One row more than the page was read: its presence is the answer, and it is not part of the page.
            c.line(format!(
                "let mut {rows} = {query}.fetch_all(&mut *tx).await?;"
            ));
            c.line(format!(
                "let {more}: bool = {rows}.len() > {var}_sql_limit as usize;"
            ));
            c.line(format!("{rows}.truncate({var}_sql_limit as usize);"));
        } else {
            c.line(format!(
                "let {rows} = {query}.fetch_all(&mut *tx).await{ran};"
            ));
        }
    } else {
        c.line(format!(
            "let {rows} = vec![{query}.fetch_optional(&mut *tx).await{ran}.ok_or_else(|| {})?];",
            page.missing
        ));
    }
    let maps = children(c, ctx, read, msg, &rows, var, id, !page.many)?;
    let leaves = ctx.service.sql_leaves(read);
    let lit = row_literal(ctx, read, &leaves, msg, "", &maps)?;
    if page.many {
        c.line(format!("let {var}: Vec<{ty}> = {rows}"));
        c.line("    .iter()");
        c.line(format!("    .map(|row| -> anyhow::Result<{ty}> {{"));
        c.line(format!("        Ok({lit})"));
        c.line("    })");
        c.line("    .collect::<anyhow::Result<Vec<_>>>()?;");
        if let Some(last) = page.last_bind {
            c.line(format!(
                "let {last}: {ty} = {var}.last().cloned().unwrap_or_default();"
            ));
        }
    } else {
        c.open(format!("let {var}: {ty} ="));
        c.line(format!("let row = &{rows}[0];"));
        c.line(lit);
        c.close_with(";");
    }
    Ok(())
}

/// An `aggregate` step: the measures over the rows of `from` that `where_clause` keeps, as one row, one row per group,
/// or a dictionary. Returns the type of the variable it binds.
pub(super) fn aggregate(
    c: &mut Code,
    ctx: &Ctx,
    step: &Step,
    from: &str,
    where_clause: &str,
    binds: &mut Vec<String>,
) -> Result<TypeRef, CodegenError> {
    let Step::Sql {
        id,
        table,
        joins,
        bind,
        many,
        into,
        descending,
        group_by,
        measures,
        dictionary,
        ..
    } = step
    else {
        return Err(internal("not an SQL step"));
    };
    let var = bind
        .as_deref()
        .ok_or_else(|| internal("an aggregate needs a variable"))?;
    let resolve: Box<SqlResolver> =
        Box::new(move |name| ctx.service.sql_column(table, joins, name));
    let mut keys: Vec<(String, ColumnType)> = Vec::new();
    for k in group_by {
        let typed = SqlTyper {
            project: ctx.project,
            scope: ctx.scope,
            resolve: &*resolve,
        }
        .typed(&k.expr, None)
        .map_err(CodegenError::Internal)?;
        keys.push((
            output(&render(ctx, &typed, binds)?, typed.ty.ty),
            typed.ty.ty,
        ));
    }
    let mut values: Vec<(String, ColumnType)> = Vec::new();
    for m in measures {
        let (sql, ty) = typed_measure(
            ctx,
            &*resolve,
            m.func,
            m.expr.as_ref(),
            m.filter.as_ref(),
            binds,
        )?;
        values.push((output(&sql, ty), ty));
    }
    // The groups come sorted by their keys, so that two calls give the same answer.
    let grouped = |list: &[String]| {
        let mut sql = format!("SELECT {} FROM {from}{where_clause}", list.join(", "));
        if !keys.is_empty() {
            let ordinals: Vec<String> = (1..=keys.len()).map(|n| n.to_string()).collect();
            let order: Vec<String> = ordinals
                .iter()
                .map(|n| format!("{n}{}", if *descending { " DESC" } else { "" }))
                .collect();
            sql.push_str(&format!(
                " GROUP BY {} ORDER BY {}",
                ordinals.join(", "),
                order.join(", ")
            ));
        }
        sql
    };
    let run = |c: &mut Code, sql: &str, binds: &[String]| {
        let reference = c.sql_ref(&sql_const_name("aggregate", table, id), sql);
        let mut q = format!("sqlx::query({reference})");
        for b in binds {
            q.push_str(&format!(".bind({})", sql_bind(b)));
        }
        q
    };

    if *dictionary {
        let ((key, key_ty), (value, value_ty)) = keys
            .first()
            .zip(values.first())
            .ok_or_else(|| internal("a dictionary needs a key and a value"))?;
        let item = value_ty.field_type();
        let rust = crate::expr::rust_scalar(&item);
        let sql = grouped(&[
            format!(
                "COALESCE({}, '') AS \"key\"",
                if *key_ty == ColumnType::String {
                    key.clone()
                } else {
                    format!("({key})::text")
                }
            ),
            format!("{value} AS \"value\""),
        ]);
        let q = run(c, &sql, binds);
        c.line(format!(
            "let {var}: std::collections::BTreeMap<String, {rust}> = {q}"
        ));
        c.line("    .fetch_all(&mut *tx)");
        c.line("    .await?");
        c.line("    .iter()");
        c.line(format!(
            "    .map(|row| -> anyhow::Result<(String, {rust})> {{ Ok((row.try_get(\"key\")?, row.try_get(\"value\")?)) }})"
        ));
        c.line("    .collect::<anyhow::Result<_>>()?;");
        return Ok(TypeRef::scalar(FieldType::map_of(item)));
    }

    let schema = into
        .as_deref()
        .ok_or_else(|| internal("an aggregate needs a schema to convert its result into"))?;
    let msg = ctx
        .project
        .message(schema)
        .ok_or_else(|| internal(format!("unknown message `{schema}`")))?;
    let list: Vec<String> = group_by
        .iter()
        .map(|k| &k.field)
        .chain(measures.iter().map(|m| &m.field))
        .zip(keys.iter().chain(&values))
        .map(|(field, (sql, _))| format!("{sql} AS {}", quoted(field)))
        .collect();
    let q = run(c, &grouped(&list), binds);
    let ty = format!("pb::{schema}");
    let mut lit = format!("{ty} {{\n");
    for f in &msg.fields {
        lit.push_str(&format!("    {}: row.try_get({:?})?,\n", f.name, f.name));
    }
    lit.push_str("    ..Default::default()\n}");
    if *many {
        c.line(format!("let {var}: Vec<{ty}> = {q}"));
        c.line("    .fetch_all(&mut *tx)");
        c.line("    .await?");
        c.line("    .iter()");
        c.line(format!("    .map(|row| -> anyhow::Result<{ty}> {{"));
        c.line(format!("        Ok({lit})"));
        c.line("    })");
        c.line("    .collect::<anyhow::Result<Vec<_>>>()?;");
    } else {
        c.open(format!("let {var}: {ty} ="));
        c.line(format!("let row = {q}.fetch_one(&mut *tx).await?;"));
        c.line(lit);
        c.close_with(";");
    }
    Ok(TypeRef {
        repeated: *many,
        ..TypeRef::message(schema)
    })
}
