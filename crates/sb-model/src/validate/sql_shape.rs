//! The rules of what a select reads beyond flat columns: nested fields, computed fields, aggregates over another table,
//! lists of children, and the `aggregate` step (measures, groups, dictionaries). Every value is typed from its column to
//! the field of the schema it fills, however deep.

use std::collections::HashSet;

use super::{Checker, Env, Scope, TypeRef};
use crate::names::is_snake_ident;
use crate::project::*;
use crate::sqlshape::{
    SqlLeaf, SqlRead, SqlResolver, SqlSource, SqlTy, SqlTyper, aggregate_resolver, aggregate_type,
    nested_anchor,
};

/// How deep a schema can nest in a row: beyond, it is a schema that contains itself.
const MAX_DEPTH: usize = 6;

/// A field path: snake_case names joined by dots.
fn is_field_path(path: &str) -> bool {
    path.split('.').all(is_snake_ident)
}

/// Whether a field of a schema can take a value of the database, and why not.
fn fits(f: &Field, ty: SqlTy, from_column: bool) -> Result<(), String> {
    if f.repeated {
        if !(from_column && ty.ty == ColumnType::Jsonb && f.ty.is_plain()) {
            return Err(
                "a list in a row is read from a `jsonb` column that holds an array of plain values"
                    .into(),
            );
        }
        return Ok(());
    }
    let same = match f.ty {
        FieldType::Json => ty.ty == ColumnType::Jsonb,
        _ => f.ty == ty.ty.field_type(),
    };
    if !same {
        return Err(format!(
            "the value is {}, the field is {}",
            ty.ty.sql(),
            TypeRef::of_field(f)
        ));
    }
    if ty.nullable && !f.optional {
        return Err("the value can be null but the field is not optional".into());
    }
    Ok(())
}

impl Checker<'_> {
    /// The fields that only one operation understands.
    pub(super) fn sql_shape_ops(&mut self, path: &str, step: &Step) {
        let Step::Sql {
            op,
            computed,
            aggregates,
            children,
            group_by,
            measures,
            dictionary,
            filter,
            lock,
            ..
        } = step
        else {
            return;
        };
        if filter.is_some() && !matches!(op, SqlOp::Select | SqlOp::Count | SqlOp::Aggregate) {
            self.error(
                "E_SQL_FILTER_OP",
                format!("{path}/filter"),
                "a filter only exists in a select, a count or an aggregate: an update or a delete uses `where`",
            );
        }
        if *op != SqlOp::Select && lock.is_some() {
            self.error(
                "E_SQL_LOCK_OP",
                format!("{path}/lock"),
                "only a select takes a lock: an update or a delete already locks the rows it writes",
            );
        }
        if *op != SqlOp::Select
            && (!computed.is_empty() || !aggregates.is_empty() || !children.is_empty())
        {
            self.error(
                "E_SQL_SHAPE_OP",
                path,
                "computed fields, aggregates per row and children only exist in a select",
            );
        }
        if *op != SqlOp::Aggregate && (!group_by.is_empty() || !measures.is_empty() || *dictionary)
        {
            self.error(
                "E_SQL_AGG_OP",
                path,
                "groups, measures and a dictionary only exist in an `aggregate` step",
            );
        }
    }

    /// The `filter` of a step: a boolean over the columns of the query and, in a select, its computed fields and
    /// aggregates per row.
    pub(super) fn sql_filter(&mut self, env: &Env, scope: &Scope, path: &str, step: &Step) {
        let Step::Sql {
            op,
            filter: Some(filter),
            ..
        } = step
        else {
            return;
        };
        let Some(mut read) = step.sql_read() else {
            return;
        };
        match op {
            SqlOp::Select => {}
            // Computed fields there are refused on their own: they would give names that mean nothing.
            SqlOp::Count | SqlOp::Aggregate => (read.computed, read.aggregates) = (&[], &[]),
            _ => return,
        }
        let fields = env.service.sql_filter_fields(self.project, scope, &read);
        let resolve = env.service.sql_filter_resolver(&read, &fields);
        let typer = SqlTyper {
            project: self.project,
            scope,
            resolve: &*resolve,
        };
        if let Err(mut why) = typer.boolean(filter) {
            let columns = env.service.sql_resolver(&read);
            if let Some(both) = fields.columns.iter().find(|f| columns(&f.name).is_some()) {
                why.push_str(&format!(
                    " (`{}` is both a column of the query and a field the select computes: rename the field)",
                    both.name
                ));
            }
            self.error("E_SQL_EXPR", format!("{path}/filter"), why);
        }
    }

    /// The rows of `read` converted into `schema`: every field of the schema, and of the schemas nested in it, is filled
    /// by a value of the right type; every computed field, aggregate and list of children fills one.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn sql_shape(
        &mut self,
        env: &Env,
        scope: &Scope,
        path: &str,
        read: &SqlRead,
        schema: &str,
        at: &str,
        depth: usize,
    ) {
        let project = self.project;
        let Some(msg) = project.message(schema) else {
            self.error(
                "E_UNKNOWN_MESSAGE",
                at,
                format!("unknown message `{schema}`"),
            );
            return;
        };
        for (i, c) in read.computed.iter().enumerate() {
            if !is_field_path(&c.field) {
                self.error(
                    "E_SQL_ALIAS_NAME",
                    format!("{path}/computed/{i}/field"),
                    format!(
                        "`{}` must be a snake_case field name (nested with dots)",
                        c.field
                    ),
                );
            }
        }
        for (i, a) in read.aggregates.iter().enumerate() {
            self.sql_row_aggregate(env, scope, &format!("{path}/aggregates/{i}"), read, a);
        }
        let leaves = env.service.sql_leaves(read);
        let mut seen: HashSet<&str> = HashSet::new();
        for leaf in &leaves {
            if !seen.insert(leaf.path.as_str()) && !matches!(leaf.source, SqlSource::Column { .. })
            {
                self.error(
                    "E_SQL_COLUMN_CLASH",
                    path,
                    format!("two values give the field `{}` of the row", leaf.path),
                );
            }
        }
        let mut used: HashSet<String> = HashSet::new();
        self.sql_fill(
            env,
            scope,
            path,
            read,
            &leaves,
            msg,
            "",
            &[],
            at,
            depth,
            &mut used,
        );
        for (i, c) in read.computed.iter().enumerate() {
            if !used.contains(&c.field) {
                self.error(
                    "E_SQL_INTO_FIELD",
                    format!("{path}/computed/{i}/field"),
                    format!("`{schema}` has no field `{}` to fill", c.field),
                );
            }
        }
        for (i, a) in read.aggregates.iter().enumerate() {
            if !used.contains(&a.field) {
                self.error(
                    "E_SQL_INTO_FIELD",
                    format!("{path}/aggregates/{i}/field"),
                    format!("`{schema}` has no field `{}` to fill", a.field),
                );
            }
        }
        for (i, c) in read.children.iter().enumerate() {
            if !used.contains(&c.field) {
                self.error(
                    "E_SQL_INTO_FIELD",
                    format!("{path}/children/{i}/field"),
                    format!("`{schema}` has no list of a schema `{}` to fill", c.field),
                );
            }
        }
    }

    /// The fields of `msg`, read under `prefix` (`supplier.` for the schema of the field `supplier`). `present` are the
    /// left-joined tables known to have matched here: the ones whose absence makes an enclosing object null.
    #[allow(clippy::too_many_arguments)]
    fn sql_fill(
        &mut self,
        env: &Env,
        scope: &Scope,
        path: &str,
        read: &SqlRead,
        leaves: &[SqlLeaf],
        msg: &Message,
        prefix: &str,
        present: &[&str],
        at: &str,
        depth: usize,
        used: &mut HashSet<String>,
    ) {
        let project = self.project;
        for f in &msg.fields {
            let fp = format!("{prefix}{}", f.name);
            let refuse = |me: &mut Self, why: String| {
                me.error(
                    "E_SQL_INTO_FIELD",
                    at,
                    format!(
                        "`{}.{}` cannot be read from `{}`: {why}",
                        msg.name, f.name, read.table
                    ),
                );
            };
            match (&f.ty, f.repeated) {
                (FieldType::Message { name }, false) => {
                    let sub = format!("{fp}.");
                    let filled = leaves.iter().any(|l| l.path.starts_with(&sub))
                        || read.children.iter().any(|c| c.field.starts_with(&sub));
                    if !filled {
                        refuse(
                            self,
                            format!("nothing fills it: name its fields `{fp}.<field>` (`columnAs`, a computed field, an aggregate)"),
                        );
                        continue;
                    }
                    let Some(inner) = project.message(name) else {
                        continue; // reported with the schema
                    };
                    if depth >= MAX_DEPTH {
                        refuse(self, "the schemas nest too deep (a schema that contains itself?)".into());
                        continue;
                    }
                    // An optional object is null when the left-joined table that gives its columns has no match.
                    let mut here: Vec<&str> = present.to_vec();
                    if f.optional
                        && let Some(join) = nested_anchor(read, leaves, &sub)
                    {
                        here.push(&join.table);
                    }
                    self.sql_fill(
                        env,
                        scope,
                        path,
                        read,
                        leaves,
                        inner,
                        &sub,
                        &here,
                        at,
                        depth + 1,
                        used,
                    );
                }
                (FieldType::Message { name }, true) => {
                    let Some((i, child)) = read
                        .children
                        .iter()
                        .enumerate()
                        .find(|(_, c)| c.field == fp)
                    else {
                        refuse(self, format!("a list of `{name}` is read by a child (`children`, field `{fp}`)"));
                        continue;
                    };
                    used.insert(fp);
                    if depth >= MAX_DEPTH {
                        refuse(self, "the children nest too deep".into());
                        continue;
                    }
                    self.sql_child(env, scope, &format!("{path}/children/{i}"), read, child, name, depth);
                }
                (FieldType::Map { .. }, _) => refuse(
                    self,
                    "a dictionary is not read from a row: an `aggregate` step with `dictionary` binds one".into(),
                ),
                _ => {
                    let Some(leaf) = leaves.iter().find(|l| l.path == fp) else {
                        refuse(self, format!("no ticked column, computed field or aggregate gives `{fp}`"));
                        continue;
                    };
                    used.insert(fp);
                    let ty = match leaf.source {
                        SqlSource::Column { table, column, left } => Some(SqlTy::new(
                            column.ty,
                            column.nullable || left && !present.contains(&table.name.as_str()),
                        )),
                        SqlSource::Computed(c) => {
                            let i = read
                                .computed
                                .iter()
                                .position(|x| std::ptr::eq(x, c))
                                .unwrap_or_default();
                            let (table, joins) = (read.table, read.joins);
                            let resolve: Box<SqlResolver> = Box::new(move |name| {
                                let (t, col, left) = env.service.sql_column(table, joins, name)?;
                                Some((t, col, left && !present.contains(&t.name.as_str())))
                            });
                            let typer = SqlTyper { project, scope, resolve: &*resolve };
                            match typer.typed(&c.expr, None) {
                                Ok(t) => Some(t.ty),
                                Err(why) => {
                                    self.error("E_SQL_EXPR", format!("{path}/computed/{i}/expr"), why);
                                    None
                                }
                            }
                        }
                        SqlSource::Aggregate(a) => {
                            let i = read
                                .aggregates
                                .iter()
                                .position(|x| std::ptr::eq(x, a))
                                .unwrap_or_default();
                            // (An unknown table is said once, by the aggregate itself.)
                            env.service.table(&a.table).and_then(|_| {
                                self.sql_measure_type(
                                    env,
                                    scope,
                                    &format!("{path}/aggregates/{i}"),
                                    &*aggregate_resolver(env.service, a),
                                    a.func,
                                    a.expr.as_ref(),
                                    a.filter.as_ref(),
                                )
                            })
                        }
                    };
                    if let Some(ty) = ty
                        && let Err(why) = fits(f, ty, matches!(leaf.source, SqlSource::Column { .. }))
                    {
                        refuse(self, why);
                    }
                }
            }
        }
    }

    /// The type of an aggregate: its value and its filter are typed over the columns `resolve` knows.
    #[allow(clippy::too_many_arguments)]
    fn sql_measure_type<'x>(
        &mut self,
        _env: &Env,
        scope: &Scope,
        path: &str,
        resolve: &SqlResolver<'x>,
        func: SqlAggFunc,
        expr: Option<&'x SqlExpr>,
        filter: Option<&'x SqlExpr>,
    ) -> Option<SqlTy> {
        let typer = SqlTyper {
            project: self.project,
            scope,
            resolve,
        };
        let mut ok = true;
        if let Some(f) = filter
            && let Err(why) = typer.boolean(f)
        {
            self.error("E_SQL_EXPR", format!("{path}/filter"), why);
            ok = false;
        }
        let of = match expr.map(|e| typer.typed(e, None)) {
            Some(Ok(t)) => Some(t.ty),
            Some(Err(why)) => {
                self.error("E_SQL_EXPR", format!("{path}/expr"), why);
                return None;
            }
            None => None,
        };
        match aggregate_type(func, of) {
            Ok(ty) if ok => Some(ty),
            Ok(_) => None,
            Err(why) => {
                self.error("E_SQL_AGG_FUNC", format!("{path}/func"), why);
                None
            }
        }
    }

    /// An aggregate per row: a table of the service that is not in the query, matched on columns of the same type.
    fn sql_row_aggregate(
        &mut self,
        env: &Env,
        scope: &Scope,
        ap: &str,
        read: &SqlRead,
        a: &SqlAggregate,
    ) {
        if !is_field_path(&a.field) {
            self.error(
                "E_SQL_ALIAS_NAME",
                format!("{ap}/field"),
                format!(
                    "`{}` must be a snake_case field name (nested with dots)",
                    a.field
                ),
            );
        }
        let Some(t) = env.service.table(&a.table) else {
            self.error(
                "E_UNKNOWN_TABLE",
                format!("{ap}/table"),
                format!("`{}` has no table `{}`", env.service.name, a.table),
            );
            return;
        };
        if a.table == read.table || read.joins.iter().any(|j| j.table == a.table) {
            self.error(
                "E_SQL_AGG_TABLE",
                format!("{ap}/table"),
                format!(
                    "`{}` is already in the query: an aggregate counts the rows of another table",
                    a.table
                ),
            );
        }
        if a.on.is_empty() {
            self.error(
                "E_SQL_AGG_ON",
                format!("{ap}/on"),
                "say which column of the rows points to the row (`on`)",
            );
        }
        for (k, on) in a.on.iter().enumerate() {
            self.sql_link(
                env,
                &format!("{ap}/on/{k}"),
                read,
                t,
                on,
                "E_SQL_AGG_ON",
                false,
            );
        }
        for (k, c) in a.conditions.iter().enumerate() {
            self.sql_where(env, scope, &a.table, &[], c, &format!("{ap}/where/{k}"));
        }
        self.tenant_scope(t, scope, ap);
    }

    /// A pair of columns that ties the rows of `other` to the rows of `read`. `key`: the pair is used to hand the rows of
    /// a whole page to their parent, which needs a plain key.
    #[allow(clippy::too_many_arguments)]
    fn sql_link(
        &mut self,
        env: &Env,
        op: &str,
        read: &SqlRead,
        other: &Table,
        on: &SqlJoinOn,
        code: &str,
        key: bool,
    ) {
        let left = env.service.sql_column(read.table, read.joins, &on.column);
        let right = other.column(&on.ref_column);
        if left.is_none() {
            self.error(
                code,
                format!("{op}/column"),
                Self::unknown_sql_column(read.table, read.joins, &on.column),
            );
        }
        if right.is_none() {
            self.error(
                code,
                format!("{op}/refColumn"),
                format!("table `{}` has no column `{}`", other.name, on.ref_column),
            );
        }
        if let (Some((_, l, _)), Some(r)) = (left, right) {
            if l.ty != r.ty {
                self.error(
                    code,
                    op,
                    format!(
                        "`{}` is {} and `{}.{}` is {}: only columns of the same type match",
                        on.column,
                        l.ty.sql(),
                        other.name,
                        r.name,
                        r.ty.sql()
                    ),
                );
            } else if key
                && !matches!(
                    l.ty,
                    ColumnType::String | ColumnType::Uuid | ColumnType::Int32 | ColumnType::Int64
                )
            {
                self.error(
                    code,
                    op,
                    format!("a {} column cannot key a list of children: a text, a uuid or a whole number", l.ty.sql()),
                );
            }
        }
    }

    /// A list of children: a table of the service read like a select, tied to its parent by one pair of columns.
    #[allow(clippy::too_many_arguments)]
    fn sql_child(
        &mut self,
        env: &Env,
        scope: &Scope,
        cp: &str,
        parent: &SqlRead,
        child: &SqlChild,
        schema: &str,
        depth: usize,
    ) {
        if !is_field_path(&child.field) {
            self.error(
                "E_SQL_ALIAS_NAME",
                format!("{cp}/field"),
                format!(
                    "`{}` must be a snake_case field name (nested with dots)",
                    child.field
                ),
            );
        }
        let Some(t) = env.service.table(&child.table) else {
            self.error(
                "E_UNKNOWN_TABLE",
                format!("{cp}/table"),
                format!("`{}` has no table `{}`", env.service.name, child.table),
            );
            return;
        };
        if child.on.len() != 1 {
            self.error(
                "E_SQL_CHILD_ON",
                format!("{cp}/on"),
                "a child points to its parent by one pair of columns (`column` of the parent, `refColumn` of the child)",
            );
        }
        for (k, on) in child.on.iter().enumerate() {
            self.sql_link(
                env,
                &format!("{cp}/on/{k}"),
                parent,
                t,
                on,
                "E_SQL_CHILD_ON",
                true,
            );
        }
        if child.columns.is_empty() {
            self.error(
                "E_SQL_NO_COLUMNS",
                format!("{cp}/columns"),
                "tick at least one column to read",
            );
        }
        let known = |name: &str| {
            env.service
                .sql_column(&child.table, &child.joins, name)
                .is_some()
        };
        for (i, name) in child.columns.iter().enumerate() {
            if !known(name) {
                self.error(
                    "E_UNKNOWN_COLUMN",
                    format!("{cp}/columns/{i}"),
                    Self::unknown_sql_column(&child.table, &child.joins, name),
                );
            }
        }
        for (k, a) in &child.column_as {
            let ap = format!("{cp}/columnAs/{k}");
            if !child.columns.contains(k) {
                self.error(
                    "E_SQL_ALIAS_COLUMN",
                    &ap,
                    format!("`{k}` is not one of the columns the child reads"),
                );
            }
            if !is_field_path(a) {
                self.error(
                    "E_SQL_ALIAS_NAME",
                    &ap,
                    format!("`{a}` must be a snake_case field name (nested with dots)"),
                );
            }
        }
        for (i, c) in child.conditions.iter().enumerate() {
            self.sql_where(
                env,
                scope,
                &child.table,
                &child.joins,
                c,
                &format!("{cp}/where/{i}"),
            );
        }
        self.sql_joins_of(env, scope, cp, &child.table, &child.joins);
        let sort = child
            .order_by
            .iter()
            .map(|o| (o.as_str(), format!("{cp}/orderBy")))
            .chain(
                child
                    .then_by
                    .iter()
                    .enumerate()
                    .map(|(i, k)| (k.column.as_str(), format!("{cp}/thenBy/{i}/column"))),
            );
        for (name, at) in sort {
            if !known(name) {
                self.error(
                    "E_UNKNOWN_COLUMN",
                    at,
                    Self::unknown_sql_column(&child.table, &child.joins, name),
                );
            }
        }
        if let Some(n) = child.limit
            && (n == 0 || child.order_by.is_none())
        {
            self.error(
                "E_SQL_CHILD_LIMIT",
                format!("{cp}/limit"),
                "a limit keeps the first rows of each parent: at least 1, with an `orderBy` that says which come first",
            );
        }
        self.tenant_scope(t, scope, cp);
        self.sql_shape(
            env,
            scope,
            cp,
            &child.read(),
            schema,
            &format!("{cp}/field"),
            depth + 1,
        );
    }

    /// An `aggregate` step: measures over the rows that match, one row for all or one per group, converted into a flat
    /// schema or bound as a dictionary.
    pub(super) fn sql_aggregate(&mut self, env: &Env, path: &str, step: &Step, scope: &mut Scope) {
        let Step::Sql {
            table,
            joins,
            bind,
            columns,
            many,
            into,
            order_by,
            limit,
            missing,
            group_by,
            measures,
            dictionary,
            ..
        } = step
        else {
            return;
        };
        if !columns.is_empty() || order_by.is_some() || limit.is_some() || missing.is_some() {
            self.error(
                "E_SQL_AGG_ROWS",
                path,
                "an aggregate reads no row: leave out the columns, the sort, the limit and `missing` (the groups come sorted by their keys)",
            );
        }
        if measures.is_empty() {
            self.error(
                "E_SQL_AGG_MEASURES",
                format!("{path}/measures"),
                "say what to compute: at least one measure (`count`, `sum`, `min`, `max`, `avg`)",
            );
        }
        let project = self.project;
        let resolve: Box<SqlResolver> =
            Box::new(move |name| env.service.sql_column(table, joins, name));
        // Each key and each measure: the field it fills and its type.
        let mut fields: Vec<(&str, Option<SqlTy>)> = Vec::new();
        let mut names: HashSet<&str> = HashSet::new();
        for (i, k) in group_by.iter().enumerate() {
            let kp = format!("{path}/groupBy/{i}");
            let ty = match (SqlTyper {
                project,
                scope,
                resolve: &*resolve,
            })
            .typed(&k.expr, None)
            {
                Ok(t) if t.ty.ty == ColumnType::Jsonb => {
                    self.error(
                        "E_SQL_EXPR",
                        format!("{kp}/expr"),
                        "rows are not grouped by a jsonb value",
                    );
                    None
                }
                Ok(t) => Some(t.ty),
                Err(why) => {
                    self.error("E_SQL_EXPR", format!("{kp}/expr"), why);
                    None
                }
            };
            fields.push((&k.field, ty));
            if !is_snake_ident(&k.field) || !names.insert(&k.field) {
                self.error(
                    "E_SQL_ALIAS_NAME",
                    format!("{kp}/field"),
                    format!("`{}` must be a snake_case field name, given once", k.field),
                );
            }
        }
        for (i, m) in measures.iter().enumerate() {
            let mp = format!("{path}/measures/{i}");
            let ty = self.sql_measure_type(
                env,
                scope,
                &mp,
                &*resolve,
                m.func,
                m.expr.as_ref(),
                m.filter.as_ref(),
            );
            fields.push((&m.field, ty));
            if !is_snake_ident(&m.field) || !names.insert(&m.field) {
                self.error(
                    "E_SQL_ALIAS_NAME",
                    format!("{mp}/field"),
                    format!("`{}` must be a snake_case field name, given once", m.field),
                );
            }
        }
        let Some(var) = bind else {
            self.error(
                "E_SQL_BIND",
                format!("{path}/bind"),
                "name the variable that receives the result",
            );
            return;
        };
        self.check_var_name(var, &format!("{path}/bind"));

        if *dictionary {
            if group_by.len() != 1 || measures.len() != 1 || into.is_some() || *many {
                self.error(
                    "E_SQL_AGG_DICTIONARY",
                    format!("{path}/dictionary"),
                    "a dictionary has one key (`groupBy`) and one value (`measures`), and is neither a list (`many`) nor a schema (`into`)",
                );
                return;
            }
            let Some(value) = fields.get(1).and_then(|(_, t)| *t) else {
                return;
            };
            if value.nullable {
                self.error(
                    "E_SQL_AGG_DICTIONARY",
                    format!("{path}/measures/0/func"),
                    "the values of a dictionary are never null: `count` or `sum`",
                );
            }
            scope.bind(
                var.clone(),
                TypeRef::scalar(FieldType::map_of(value.ty.field_type())),
            );
            return;
        }
        if *many == group_by.is_empty() {
            self.error(
                "E_SQL_AGG_MANY",
                format!("{path}/many"),
                if *many {
                    "without `groupBy` an aggregate gives one row: leave `many` out"
                } else {
                    "with `groupBy` an aggregate gives one row per group: a list (`many`)"
                },
            );
        }
        let Some(schema) = into else {
            self.error(
                "E_SQL_SHAPE_INTO",
                format!("{path}/into"),
                "choose the schema the result is converted into (`into`), or bind a dictionary (`dictionary`)",
            );
            return;
        };
        let Some(msg) = project.message(schema) else {
            self.error(
                "E_UNKNOWN_MESSAGE",
                format!("{path}/into"),
                format!("unknown message `{schema}`"),
            );
            return;
        };
        for f in &msg.fields {
            let why = match fields.iter().find(|(name, _)| *name == f.name) {
                None => Err("no key and no measure of that name fills it".to_string()),
                Some((_, None)) => Ok(()),
                Some((_, Some(ty))) => fits(f, *ty, false),
            };
            if let Err(why) = why {
                self.error(
                    "E_SQL_INTO_FIELD",
                    format!("{path}/into"),
                    format!("`{schema}.{}` cannot be read from `{table}`: {why}", f.name),
                );
            }
        }
        for (name, _) in &fields {
            if msg.field(name).is_none() {
                self.error(
                    "E_SQL_INTO_FIELD",
                    format!("{path}/into"),
                    format!("`{schema}` has no field `{name}` to fill"),
                );
            }
        }
        scope.bind(
            var.clone(),
            TypeRef {
                repeated: *many,
                ..TypeRef::message(schema.clone())
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::project::*;
    use crate::{sample, validate};

    /// The step `id` of the two nested reads of the showcase, wherever it sits.
    fn step<'a>(p: &'a mut Project, id: &str) -> &'a mut Step {
        fn find<'a>(steps: &'a mut [Step], id: &str) -> Option<&'a mut Step> {
            for s in steps {
                if s.id() == id {
                    return Some(s);
                }
                let inner = match s {
                    Step::Branch {
                        then, otherwise, ..
                    } => find(then, id).or_else(|| find(otherwise, id)),
                    Step::ForEach { steps, .. } => find(steps, id),
                    _ => None,
                };
                if inner.is_some() {
                    return inner;
                }
            }
            None
        }
        p.services[0]
            .routes
            .iter_mut()
            // (Step ids are unique in a flow, not in a service.)
            .filter(|r| r.name == "list_purchase_orders" || r.name == "get_purchase_order")
            .find_map(|r| find(&mut r.steps, id))
            .unwrap_or_else(|| panic!("no step `{id}`"))
    }

    fn field<'a>(p: &'a mut Project, message: &str, name: &str) -> &'a mut Field {
        p.messages
            .iter_mut()
            .find(|m| m.name == message)
            .and_then(|m| m.fields.iter_mut().find(|f| f.name == name))
            .unwrap_or_else(|| panic!("no field `{message}.{name}`"))
    }

    /// The codes of the showcase once `change` broke one thing in it.
    fn broken(change: impl FnOnce(&mut Project)) -> Vec<String> {
        let mut p = sample::showcase();
        change(&mut p);
        validate(&p).into_iter().map(|d| d.code).collect()
    }

    fn column(name: &str) -> SqlExpr {
        SqlExpr::Column {
            column: name.into(),
        }
    }

    fn value(v: serde_json::Value) -> SqlExpr {
        SqlExpr::Value {
            value: Expr::Literal { value: v },
        }
    }

    fn compare(left: SqlExpr, right: SqlExpr) -> SqlExpr {
        SqlExpr::Compare {
            op: CmpOp::Eq,
            left: Box::new(left),
            right: Box::new(right),
        }
    }

    /// Replaces the expression of the first computed field of the list.
    fn with_computed(expr: SqlExpr) -> Vec<String> {
        broken(|p| {
            if let Step::Sql { computed, .. } = step(p, "n7") {
                computed[0].expr = expr;
            }
        })
    }

    /// Gives the list of the showcase a `filter`, after `change`.
    fn with_filter(filter: SqlExpr, change: impl FnOnce(&mut Step)) -> Vec<String> {
        broken(|p| {
            let s = step(p, "n7");
            if let Step::Sql { filter: f, .. } = s {
                *f = Some(filter);
            }
            change(s);
        })
    }

    #[test]
    fn a_filter_names_columns_and_the_fields_of_the_row() {
        let late = || column("is_late");
        assert_eq!(with_filter(late(), |_| {}), Vec::<String>::new());
        // An unknown name, and something that is not a boolean.
        for expr in [compare(column("nope"), value(json!(1))), column("po_id")] {
            assert_eq!(with_filter(expr, |_| {}), ["E_SQL_EXPR"]);
        }
        // A field that has the name of a column of the query cannot be told apart from it.
        let codes = with_filter(compare(column("status"), value(json!("x"))), |s| {
            if let Step::Sql { computed, .. } = s {
                let mut same = computed[0].clone();
                same.field = "status".into();
                computed.push(same);
            }
        });
        assert!(codes.contains(&"E_SQL_EXPR".to_string()), "{codes:?}");
        let codes = with_filter(late(), |s| {
            if let Step::Sql { op, .. } = s {
                *op = SqlOp::Delete;
            }
        });
        assert!(codes.contains(&"E_SQL_FILTER_OP".to_string()), "{codes:?}");
    }

    #[test]
    fn the_nested_reads_of_the_showcase_are_valid() {
        assert_eq!(broken(|_| {}), Vec::<String>::new());
    }

    #[test]
    fn every_field_of_a_nested_schema_is_filled() {
        // `supplier.name` is not read any more: the schema asks for it.
        let codes = broken(|p| {
            if let Step::Sql {
                columns, column_as, ..
            } = step(p, "n7")
            {
                columns.retain(|c| c != "suppliers.name");
                column_as.remove("suppliers.name");
            }
        });
        assert_eq!(codes, ["E_SQL_INTO_FIELD"]);
        // A nested schema nothing reads at all.
        let codes = broken(|p| {
            if let Step::Sql {
                columns, column_as, ..
            } = step(p, "n7")
            {
                columns.retain(|c| !c.starts_with("suppliers."));
                column_as.retain(|k, _| !k.starts_with("suppliers."));
            }
        });
        assert_eq!(codes, ["E_SQL_INTO_FIELD"]);
    }

    #[test]
    fn types_are_checked_from_the_column_to_the_nested_field() {
        // A text column into a number, two levels down.
        let codes = broken(|p| field(p, "SupplierRef", "code").ty = FieldType::Int32);
        assert!(codes.contains(&"E_SQL_INTO_FIELD".to_string()), "{codes:?}");
        // A computed boolean, a sum and a field of a child row.
        for (message, name) in [
            ("PurchaseOrderItem", "is_late"),
            ("PurchaseOrderItem", "total_amount"),
            ("PurchaseOrderLine", "line_amount"),
        ] {
            let codes = broken(|p| field(p, message, name).ty = FieldType::String);
            assert!(
                codes.contains(&"E_SQL_INTO_FIELD".to_string()),
                "{message}.{name}: {codes:?}"
            );
        }
    }

    #[test]
    fn an_object_read_through_a_left_join_is_optional_or_its_fields_are() {
        // `warehouse` is not optional any more: its columns can be null.
        let codes = broken(|p| field(p, "PurchaseOrderItem", "warehouse").optional = false);
        assert!(
            !codes.is_empty() && codes.iter().all(|c| c == "E_SQL_INTO_FIELD"),
            "{codes:?}"
        );
        // The supplier is joined for sure: an optional field is fine, and never null.
        let codes = broken(|p| field(p, "PurchaseOrderItem", "supplier").optional = true);
        assert_eq!(codes, Vec::<String>::new());
    }

    #[test]
    fn free_json_and_lists_are_read_from_jsonb_columns() {
        // Free JSON from a text column.
        let codes = broken(|p| field(p, "PurchaseOrderItem", "status").ty = FieldType::Json);
        assert_eq!(codes, ["E_SQL_INTO_FIELD"]);
        // A list from a text column.
        let codes = broken(|p| field(p, "PurchaseOrderItem", "number").repeated = true);
        assert_eq!(codes, ["E_SQL_INTO_FIELD"]);
        // A nullable jsonb into free JSON that is not optional.
        let codes = broken(|p| field(p, "PurchaseOrderItem", "conditions").optional = false);
        assert_eq!(codes, ["E_SQL_INTO_FIELD"]);
        // A dictionary is not read from a row.
        let codes = broken(|p| {
            field(p, "PurchaseOrderItem", "conditions").ty = FieldType::map_of(FieldType::Int64)
        });
        assert_eq!(codes, ["E_SQL_INTO_FIELD"]);
    }

    #[test]
    fn sql_expressions_are_typed() {
        // A text compared with a number; an unknown column; arithmetic on a text; Rust code.
        for expr in [
            compare(column("status"), column("po_id")),
            compare(column("nope"), value(json!(1))),
            SqlExpr::Arith {
                op: SqlArith::Add,
                left: Box::new(column("status")),
                right: Box::new(value(json!(1))),
            },
            SqlExpr::Value {
                value: Expr::Raw {
                    code: "true".into(),
                },
            },
            SqlExpr::And { all: vec![] },
            SqlExpr::Bucket {
                expr: Box::new(column("created_at")),
                unit: SqlBucket::Day,
                time_zone: "Mars/Olympus".into(),
            },
        ] {
            let codes = with_computed(expr.clone());
            assert_eq!(codes, ["E_SQL_EXPR"], "{expr:?}");
        }
        // A literal takes the type of the other side: a timestamp column compared with a text that is one.
        let codes = with_computed(SqlExpr::Coalesce {
            args: vec![
                SqlExpr::Compare {
                    op: CmpOp::Gt,
                    left: Box::new(column("created_at")),
                    right: Box::new(value(json!("2026-01-01T00:00:00Z"))),
                },
                value(json!(false)),
            ],
        });
        assert_eq!(codes, Vec::<String>::new());
        // A boolean that can be null needs an optional field.
        let codes = with_computed(compare(
            column("expected_at"),
            SqlExpr::Value { value: Expr::Now },
        ));
        assert_eq!(codes, ["E_SQL_INTO_FIELD"]);
    }

    #[test]
    fn an_aggregate_per_row_reads_another_table_tied_by_columns_of_one_type() {
        let with = |change: fn(&mut SqlAggregate)| {
            broken(|p| {
                if let Step::Sql { aggregates, .. } = step(p, "n7") {
                    change(&mut aggregates[2]);
                }
            })
        };
        assert_eq!(with(|a| a.table = "nope".into()), ["E_UNKNOWN_TABLE"]);
        assert!(with(|a| a.table = "suppliers".into()).contains(&"E_SQL_AGG_TABLE".to_string()));
        assert_eq!(with(|a| a.on.clear()), ["E_SQL_AGG_ON"]);
        assert_eq!(with(|a| a.on[0].column = "number".into()), ["E_SQL_AGG_ON"]);
        assert_eq!(
            with(|a| a.on[0].ref_column = "nope".into()),
            ["E_SQL_AGG_ON"]
        );
        // A sum needs a number; a count takes no value; what is summed is a column of the aggregated table.
        assert_eq!(with(|a| a.expr = Some(column("sku"))), ["E_SQL_AGG_FUNC"]);
        assert_eq!(with(|a| a.expr = None), ["E_SQL_AGG_FUNC"]);
        assert_eq!(with(|a| a.func = SqlAggFunc::Count), ["E_SQL_AGG_FUNC"]);
        assert_eq!(with(|a| a.expr = Some(column("number"))), ["E_SQL_EXPR"]);
        // A maximum is null without a row: the field must be optional. An average is a double.
        assert_eq!(with(|a| a.func = SqlAggFunc::Max), ["E_SQL_INTO_FIELD"]);
        assert_eq!(with(|a| a.func = SqlAggFunc::Avg), ["E_SQL_INTO_FIELD"]);
        // A distinct count needs a value, of any type, and is an integer that is never null.
        assert_eq!(
            with(|a| {
                a.func = SqlAggFunc::CountDistinct;
                a.expr = None;
            }),
            ["E_SQL_AGG_FUNC"]
        );
        assert_eq!(
            with(|a| {
                a.func = SqlAggFunc::CountDistinct;
                a.expr = Some(column("sku"));
            }),
            Vec::<String>::new()
        );
        // A field the schema does not have.
        assert!(with(|a| a.field = "nope".into()).contains(&"E_SQL_INTO_FIELD".to_string()));
    }

    #[test]
    fn a_list_of_children_is_tied_to_its_parent_by_one_plain_key() {
        let with = |change: fn(&mut SqlChild)| {
            broken(|p| {
                if let Step::Sql { children, .. } = step(p, "n7") {
                    change(&mut children[0]);
                }
            })
        };
        assert_eq!(with(|c| c.table = "nope".into()), ["E_UNKNOWN_TABLE"]);
        assert_eq!(with(|c| c.on.clear()), ["E_SQL_CHILD_ON"]);
        assert_eq!(
            with(|c| c.on[0].column = "number".into()),
            ["E_SQL_CHILD_ON"]
        );
        assert_eq!(
            with(|c| c.columns.push("nope".into())),
            ["E_UNKNOWN_COLUMN"]
        );
        assert_eq!(
            with(|c| c.order_by = Some("nope".into())),
            ["E_UNKNOWN_COLUMN"]
        );
        assert_eq!(with(|c| c.computed.clear()), ["E_SQL_INTO_FIELD"]);
        // A child that fills no field, and so a list that nothing fills.
        let codes = with(|c| c.field = "rows".into());
        assert!(
            codes.iter().all(|c| c == "E_SQL_INTO_FIELD") && codes.len() == 2,
            "{codes:?}"
        );
        // The lines belong to a tenant: without its variable, the children cannot be read.
        let codes = broken(|p| {
            p.services[0]
                .routes
                .iter_mut()
                .find(|r| r.name == "list_purchase_orders")
                .unwrap()
                .steps
                .retain(|s| !matches!(s, Step::Let { name, .. } if name == "tenant_id"));
        });
        assert!(codes.contains(&"E_TENANT_SCOPE".to_string()), "{codes:?}");
    }

    #[test]
    fn a_shaped_read_fills_a_schema_and_only_a_select_is_shaped() {
        let codes = broken(|p| {
            if let Step::Sql { into, many, .. } = step(p, "d6") {
                (*into, *many) = (None, false);
            }
        });
        assert!(codes.contains(&"E_SQL_SHAPE_INTO".to_string()), "{codes:?}");
        let codes = broken(|p| {
            if let Step::Sql { op, .. } = step(p, "d6") {
                *op = SqlOp::Delete;
            }
        });
        assert!(codes.contains(&"E_SQL_SHAPE_OP".to_string()), "{codes:?}");
        let codes = broken(|p| {
            if let Step::Sql { dictionary, .. } = step(p, "d6") {
                *dictionary = true;
            }
        });
        assert_eq!(codes, ["E_SQL_AGG_OP"]);
    }

    #[test]
    fn an_aggregate_step_gives_one_row_a_list_or_a_dictionary() {
        let with = |id: &'static str, change: fn(&mut Step)| broken(move |p| change(step(p, id)));
        // One row of measures.
        assert_eq!(
            with("d7", |s| {
                if let Step::Sql { measures, .. } = s {
                    measures.clear();
                }
            }),
            [
                "E_SQL_AGG_MEASURES",
                "E_SQL_INTO_FIELD",
                "E_SQL_INTO_FIELD",
                "E_SQL_INTO_FIELD",
                "E_SQL_INTO_FIELD"
            ]
        );
        assert_eq!(
            with("d7", |s| {
                if let Step::Sql { many, .. } = s {
                    *many = true;
                }
            }),
            ["E_SQL_AGG_MANY", "E_TYPE_MISMATCH"]
        );
        assert_eq!(
            with("d7", |s| {
                if let Step::Sql { columns, .. } = s {
                    columns.push("sku".into());
                }
            }),
            ["E_SQL_AGG_ROWS"]
        );
        assert!(
            with("d7", |s| {
                if let Step::Sql { into, .. } = s {
                    *into = None;
                }
            })
            .contains(&"E_SQL_SHAPE_INTO".to_string())
        );
        // A measure the schema has no field for, and a field no measure fills.
        assert_eq!(
            with("d7", |s| {
                if let Step::Sql { measures, .. } = s {
                    measures[0].field = "nope".into();
                }
            }),
            ["E_SQL_INTO_FIELD", "E_SQL_INTO_FIELD"]
        );
        // One row per group is a list.
        assert_eq!(
            with("n9", |s| {
                if let Step::Sql { many, .. } = s {
                    *many = false;
                }
            }),
            ["E_SQL_AGG_MANY", "E_TYPE_MISMATCH"]
        );
        // A dictionary: one key, one value that is never null.
        assert_eq!(
            with("n8", |s| {
                if let Step::Sql { group_by, .. } = s {
                    group_by.clear();
                }
            })[0],
            "E_SQL_AGG_DICTIONARY"
        );
        assert!(
            with("n8", |s| {
                if let Step::Sql { measures, .. } = s {
                    measures[0] = SqlMeasure {
                        field: "latest".into(),
                        func: SqlAggFunc::Max,
                        expr: Some(SqlExpr::Column {
                            column: "po_id".into(),
                        }),
                        filter: None,
                    };
                }
            })
            .contains(&"E_SQL_AGG_DICTIONARY".to_string())
        );
    }

    #[test]
    fn a_dictionary_is_typed_by_its_values() {
        // The count is an int64: a dictionary of texts does not take it.
        let codes = broken(|p| {
            field(p, "PurchaseOrdersPage", "by_status").ty = FieldType::map_of(FieldType::String)
        });
        assert_eq!(codes, ["E_TYPE_MISMATCH"]);
    }

    #[test]
    fn an_object_is_checked_field_by_field() {
        let with = |change: fn(&mut Expr)| {
            broken(|p| {
                if let Step::Respond { fields, .. } = step(p, "n10") {
                    change(&mut fields[1].value);
                }
            })
        };
        fn object(e: &mut Expr) -> (&mut String, &mut Vec<Assignment>) {
            match e {
                Expr::Object { schema, fields } => (schema, fields),
                _ => panic!("not an object"),
            }
        }
        assert_eq!(
            with(|e| *object(e).0 = "Nope".into()),
            ["E_UNKNOWN_MESSAGE"]
        );
        // The object of another schema than the field's.
        assert_eq!(
            with(|e| {
                *e = Expr::Object {
                    schema: "DayCount".into(),
                    fields: vec![],
                }
            }),
            ["E_TYPE_MISMATCH"]
        );
        assert_eq!(
            with(|e| object(e).1[0].field = "nope".into()),
            ["E_UNKNOWN_FIELD"]
        );
        assert_eq!(
            with(|e| {
                object(e).1[0].value = Expr::Literal {
                    value: json!("one"),
                }
            }),
            ["E_TYPE_MISMATCH"]
        );
        // The fields left out take their default value.
        assert_eq!(with(|e| object(e).1.clear()), Vec::<String>::new());
        // An object where a number is expected.
        let codes = broken(|p| {
            if let Step::Let { value, .. } = step(p, "n5") {
                *value = Expr::Object {
                    schema: "PageInfo".into(),
                    fields: vec![],
                };
            }
        });
        assert_eq!(codes, ["E_TYPE_MISMATCH"]);
    }

    #[test]
    fn a_list_grows_by_appending_elements_of_its_type() {
        let with = |change: fn(&mut Project)| broken(change);
        assert_eq!(
            with(|p| {
                if let Step::Let { mutable, .. } = step(p, "d8") {
                    *mutable = false;
                }
            }),
            ["E_ASSIGN_IMMUTABLE"]
        );
        assert_eq!(
            with(|p| {
                if let Step::Append { list, .. } = step(p, "d11") {
                    *list = "nope".into();
                }
            }),
            ["E_UNKNOWN_VAR"]
        );
        assert_eq!(
            with(|p| {
                if let Step::Append { list, .. } = step(p, "d11") {
                    *list = "tenant_id".into();
                }
            }),
            ["E_APPEND_LIST"]
        );
        assert_eq!(
            with(|p| {
                if let Step::Append { value, .. } = step(p, "d11") {
                    *value = Expr::Path {
                        path: "line".into(),
                    };
                }
            }),
            ["E_TYPE_MISMATCH"]
        );
        // A list of a schema starts empty.
        assert_eq!(
            with(|p| {
                if let Step::Let { value, .. } = step(p, "d8") {
                    *value = Expr::Literal { value: json!([1]) };
                }
            })[0],
            "E_LET_VALUE"
        );
    }

    #[test]
    fn a_project_without_shaped_reads_keeps_its_file_as_it_was() {
        // The new fields are left out of the file when they are empty, and an old file without them opens.
        let p = sample::orders();
        let text = serde_json::to_string(&p).unwrap();
        for word in [
            "\"computed\"",
            "\"aggregates\"",
            "\"children\"",
            "\"groupBy\"",
            "\"measures\"",
            "\"dictionary\"",
        ] {
            assert!(!text.contains(word), "{word}");
        }
        assert_eq!(serde_json::from_str::<Project>(&text).unwrap(), p);
        // And the showcase, with all of them, reads back as it was written.
        let p = sample::showcase();
        let text = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<Project>(&text).unwrap(), p);
    }
}
