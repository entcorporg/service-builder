//! What a select reads beyond flat columns, resolved once for the validator and the generator: the fields of the row
//! (a column, a value the database computes, an aggregate over another table), where each lands in the schema (a path,
//! nested with dots), and the type of every SQL expression.

use std::collections::BTreeMap;

use crate::project::{
    CmpOp, Column, ColumnType, Expr, FieldType, Message, Project, Service, SqlAggFunc,
    SqlAggregate, SqlArith, SqlBucket, SqlChild, SqlComputed, SqlExpr, SqlJoin, SqlJoinKind, Step,
    Table,
};
use crate::typing::{Scope, TypeRef, expr_type, infer_literal, is_time_zone};

/// What a select, or a child of one, reads: the same fields whatever carries them.
#[derive(Debug, Clone, Copy)]
pub struct SqlRead<'a> {
    pub table: &'a str,
    pub joins: &'a [SqlJoin],
    pub columns: &'a [String],
    pub column_as: &'a BTreeMap<String, String>,
    pub computed: &'a [SqlComputed],
    pub aggregates: &'a [SqlAggregate],
    pub children: &'a [SqlChild],
}

impl Step {
    /// What an SQL step reads.
    pub fn sql_read(&self) -> Option<SqlRead<'_>> {
        let Step::Sql {
            table,
            joins,
            columns,
            column_as,
            computed,
            aggregates,
            children,
            ..
        } = self
        else {
            return None;
        };
        Some(SqlRead {
            table,
            joins,
            columns,
            column_as,
            computed,
            aggregates,
            children,
        })
    }
}

impl SqlChild {
    pub fn read(&self) -> SqlRead<'_> {
        SqlRead {
            table: &self.table,
            joins: &self.joins,
            columns: &self.columns,
            column_as: &self.column_as,
            computed: &self.computed,
            aggregates: &self.aggregates,
            children: &self.children,
        }
    }
}

impl SqlRead<'_> {
    /// Whether the rows are more than flat columns: a nested field, a computed one, an aggregate, a list of children, or
    /// a schema with a field that only this reading fills (a schema, a list, free JSON).
    pub fn is_shaped(&self, into: Option<&Message>) -> bool {
        !self.computed.is_empty()
            || !self.aggregates.is_empty()
            || !self.children.is_empty()
            || self.column_as.values().any(|a| a.contains('.'))
            || into.is_some_and(|m| {
                m.fields.iter().any(|f| {
                    f.repeated
                        || matches!(
                            f.ty,
                            FieldType::Message { .. } | FieldType::Json | FieldType::Map { .. }
                        )
                })
            })
    }
}

/// The type of a value in the database, and whether it can be null.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SqlTy {
    pub ty: ColumnType,
    pub nullable: bool,
}

impl SqlTy {
    pub fn new(ty: ColumnType, nullable: bool) -> Self {
        Self { ty, nullable }
    }

    /// What a flow reads it as.
    pub fn type_ref(self) -> TypeRef {
        TypeRef {
            ty: self.ty.field_type(),
            repeated: false,
            optional: self.nullable,
        }
    }
}

fn is_numeric(ty: ColumnType) -> bool {
    matches!(
        ty,
        ColumnType::Int32 | ColumnType::Int64 | ColumnType::Float | ColumnType::Double
    )
}

/// The type two numbers give together: a double as soon as one is not whole, the widest whole number otherwise.
fn promoted(a: ColumnType, b: ColumnType) -> ColumnType {
    let float = |t| matches!(t, ColumnType::Float | ColumnType::Double);
    if float(a) || float(b) {
        ColumnType::Double
    } else if a == ColumnType::Int64 || b == ColumnType::Int64 {
        ColumnType::Int64
    } else {
        ColumnType::Int32
    }
}

/// Whether two values can be compared: two numbers, two texts (a uuid is one), two timestamps, two booleans.
fn comparable(a: ColumnType, b: ColumnType) -> bool {
    let text = |t| matches!(t, ColumnType::String | ColumnType::Uuid);
    a == b && a != ColumnType::Jsonb || is_numeric(a) && is_numeric(b) || text(a) && text(b)
}

fn column_type_of(ty: &FieldType) -> Option<ColumnType> {
    Some(match ty {
        FieldType::String => ColumnType::String,
        FieldType::Uuid => ColumnType::Uuid,
        FieldType::Bool => ColumnType::Bool,
        FieldType::Int32 => ColumnType::Int32,
        FieldType::Int64 => ColumnType::Int64,
        FieldType::Float => ColumnType::Float,
        FieldType::Double => ColumnType::Double,
        FieldType::Json => ColumnType::Jsonb,
        _ => return None,
    })
}

/// An SQL expression with the type of each of its parts: what the generator writes, with nothing left to work out.
#[derive(Debug, Clone)]
pub struct SqlTyped<'a> {
    pub ty: SqlTy,
    pub node: SqlNode<'a>,
}

#[derive(Debug, Clone)]
pub enum SqlNode<'a> {
    Column {
        table: &'a Table,
        column: &'a Column,
    },
    /// The database clock.
    Now,
    /// A value of the flow, lowered as a `flow` and bound to the statement.
    Value {
        value: &'a Expr,
        flow: TypeRef,
    },
    Arith {
        op: SqlArith,
        left: Box<SqlTyped<'a>>,
        right: Box<SqlTyped<'a>>,
    },
    Compare {
        op: CmpOp,
        left: Box<SqlTyped<'a>>,
        right: Box<SqlTyped<'a>>,
    },
    And(Vec<SqlTyped<'a>>),
    Or(Vec<SqlTyped<'a>>),
    Not(Box<SqlTyped<'a>>),
    IsNull(Box<SqlTyped<'a>>),
    Case {
        cases: Vec<(SqlTyped<'a>, SqlTyped<'a>)>,
        otherwise: Box<SqlTyped<'a>>,
    },
    Coalesce(Vec<SqlTyped<'a>>),
    Bucket {
        expr: Box<SqlTyped<'a>>,
        unit: SqlBucket,
        time_zone: &'a str,
    },
}

/// The table and column a name stands for, and whether null is possible because of a left join.
pub type SqlResolver<'a> = dyn Fn(&str) -> Option<(&'a Table, &'a Column, bool)> + 'a;

/// What types the expressions of a query: the project and the variables for the values of the flow, the tables for the
/// columns.
pub struct SqlTyper<'a, 'r> {
    pub project: &'r Project,
    pub scope: &'r Scope,
    pub resolve: &'r SqlResolver<'a>,
}

impl<'a> SqlTyper<'a, '_> {
    /// Whether the expression is a literal written in the step: it has no type of its own.
    fn is_literal(expr: &SqlExpr) -> bool {
        matches!(
            expr,
            SqlExpr::Value {
                value: Expr::Literal { .. }
            }
        )
    }

    /// A boolean: the condition of a case, a filter, an operand of `and`.
    pub fn boolean(&self, expr: &'a SqlExpr) -> Result<SqlTyped<'a>, String> {
        let t = self.typed(expr, Some(ColumnType::Bool))?;
        if t.ty.ty != ColumnType::Bool {
            return Err(format!(
                "a condition is a boolean, this is {}",
                t.ty.ty.sql()
            ));
        }
        Ok(t)
    }

    /// Two operands typed together: a literal takes the type of the other side when that one is not a number.
    fn pair(
        &self,
        left: &'a SqlExpr,
        right: &'a SqlExpr,
    ) -> Result<(SqlTyped<'a>, SqlTyped<'a>), String> {
        let hint_of = |t: &SqlTyped| Some(t.ty.ty).filter(|ty| !is_numeric(*ty));
        if Self::is_literal(left) && !Self::is_literal(right) {
            let r = self.typed(right, None)?;
            let l = self.typed(left, hint_of(&r))?;
            Ok((l, r))
        } else {
            let l = self.typed(left, None)?;
            let r = self.typed(right, hint_of(&l))?;
            Ok((l, r))
        }
    }

    /// The expression with its type. `hint` is the type the context wants: it types the literals and the flow values.
    pub fn typed(
        &self,
        expr: &'a SqlExpr,
        hint: Option<ColumnType>,
    ) -> Result<SqlTyped<'a>, String> {
        let bool_ty = |nullable| SqlTy::new(ColumnType::Bool, nullable);
        match expr {
            SqlExpr::Column { column } => {
                let (table, col, left) = (self.resolve)(column)
                    .ok_or_else(|| format!("`{column}` is not a column of the query"))?;
                Ok(SqlTyped {
                    ty: SqlTy::new(col.ty, col.nullable || left),
                    node: SqlNode::Column { table, column: col },
                })
            }
            SqlExpr::Value { value: Expr::Now } => Ok(SqlTyped {
                ty: SqlTy::new(ColumnType::Timestamp, false),
                node: SqlNode::Now,
            }),
            SqlExpr::Value {
                value: Expr::Raw { .. },
            } => Err(
                "Rust code has no place in a query: use a path, a literal or an operation".into(),
            ),
            SqlExpr::Value { value } => {
                let want = hint.map(|h| TypeRef::scalar(h.field_type()));
                if want.is_none()
                    && let Expr::Literal { value: lit } = value
                    && infer_literal(lit).is_none()
                {
                    return Err(format!("the literal {lit} has no type here"));
                }
                let got = expr_type(self.project, self.scope, value, want.as_ref())?
                    .ok_or("a value of the flow with no type")?;
                if got.repeated {
                    return Err(format!(
                        "a {got} is a list: a query computes on single values"
                    ));
                }
                let ty = match hint {
                    Some(h) if h.field_type().assignable_from(&got.ty) => h,
                    Some(h) => {
                        return Err(format!("a {got} stands where a {} is expected", h.sql()));
                    }
                    None => column_type_of(&got.ty)
                        .ok_or_else(|| format!("a {got} cannot be used in a query"))?,
                };
                let flow = TypeRef {
                    ty: ty.field_type(),
                    repeated: false,
                    optional: got.optional,
                };
                Ok(SqlTyped {
                    ty: SqlTy::new(ty, got.optional),
                    node: SqlNode::Value { value, flow },
                })
            }
            SqlExpr::Arith { op, left, right } => {
                let (l, r) = self.pair(left, right)?;
                for side in [&l, &r] {
                    if !is_numeric(side.ty.ty) {
                        return Err(format!(
                            "`{}` works on numbers, found {}",
                            op.sql(),
                            side.ty.ty.sql()
                        ));
                    }
                }
                Ok(SqlTyped {
                    ty: SqlTy::new(promoted(l.ty.ty, r.ty.ty), l.ty.nullable || r.ty.nullable),
                    node: SqlNode::Arith {
                        op: *op,
                        left: Box::new(l),
                        right: Box::new(r),
                    },
                })
            }
            SqlExpr::Compare { op, left, right } => {
                let (l, r) = self.pair(left, right)?;
                if !comparable(l.ty.ty, r.ty.ty) {
                    return Err(format!(
                        "{} cannot be compared with {}",
                        l.ty.ty.sql(),
                        r.ty.ty.sql()
                    ));
                }
                Ok(SqlTyped {
                    ty: bool_ty(l.ty.nullable || r.ty.nullable),
                    node: SqlNode::Compare {
                        op: *op,
                        left: Box::new(l),
                        right: Box::new(r),
                    },
                })
            }
            SqlExpr::And { all: parts } | SqlExpr::Or { any: parts } => {
                if parts.is_empty() {
                    return Err("give at least one condition".into());
                }
                let parts = parts
                    .iter()
                    .map(|p| self.boolean(p))
                    .collect::<Result<Vec<_>, _>>()?;
                let nullable = parts.iter().any(|p| p.ty.nullable);
                Ok(SqlTyped {
                    ty: bool_ty(nullable),
                    node: if matches!(expr, SqlExpr::And { .. }) {
                        SqlNode::And(parts)
                    } else {
                        SqlNode::Or(parts)
                    },
                })
            }
            SqlExpr::Not { expr } => {
                let inner = self.boolean(expr)?;
                Ok(SqlTyped {
                    ty: inner.ty,
                    node: SqlNode::Not(Box::new(inner)),
                })
            }
            SqlExpr::IsNull { expr } => {
                let inner = self.typed(expr, None)?;
                Ok(SqlTyped {
                    ty: bool_ty(false),
                    node: SqlNode::IsNull(Box::new(inner)),
                })
            }
            SqlExpr::Case { cases, otherwise } => {
                if cases.is_empty() {
                    return Err("a choice needs at least one case".into());
                }
                // The type of the whole: what the context wants, or the first value that has a type of its own.
                let values = || cases.iter().map(|c| &c.then).chain([otherwise.as_ref()]);
                let ty = match hint {
                    Some(h) => h,
                    None => {
                        let first = values()
                            .find(|v| !Self::is_literal(v))
                            .or_else(|| values().next())
                            .expect("a case has a value");
                        self.typed(first, None)?.ty.ty
                    }
                };
                let value = |v: &'a SqlExpr| -> Result<SqlTyped<'a>, String> {
                    let t = self.typed(v, Some(ty))?;
                    if t.ty.ty != ty {
                        return Err(format!(
                            "the cases give {} and {}: one type for all",
                            ty.sql(),
                            t.ty.ty.sql()
                        ));
                    }
                    Ok(t)
                };
                let mut typed_cases = Vec::new();
                for c in cases {
                    typed_cases.push((self.boolean(&c.when)?, value(&c.then)?));
                }
                let otherwise = value(otherwise)?;
                let nullable =
                    otherwise.ty.nullable || typed_cases.iter().any(|(_, t)| t.ty.nullable);
                Ok(SqlTyped {
                    ty: SqlTy::new(ty, nullable),
                    node: SqlNode::Case {
                        cases: typed_cases,
                        otherwise: Box::new(otherwise),
                    },
                })
            }
            SqlExpr::Coalesce { args } => {
                let Some(first) = args.iter().find(|a| !Self::is_literal(a)).or(args.first())
                else {
                    return Err("give at least one value".into());
                };
                let ty = match hint {
                    Some(h) => h,
                    None => self.typed(first, None)?.ty.ty,
                };
                let mut parts = Vec::new();
                for a in args {
                    let t = self.typed(a, Some(ty))?;
                    if t.ty.ty != ty {
                        return Err(format!(
                            "the values are {} and {}: one type for all",
                            ty.sql(),
                            t.ty.ty.sql()
                        ));
                    }
                    parts.push(t);
                }
                // Null only when every value can be.
                let nullable = parts.iter().all(|p| p.ty.nullable);
                Ok(SqlTyped {
                    ty: SqlTy::new(ty, nullable),
                    node: SqlNode::Coalesce(parts),
                })
            }
            SqlExpr::Bucket {
                expr,
                unit,
                time_zone,
            } => {
                let inner = self.typed(expr, Some(ColumnType::Timestamp))?;
                if inner.ty.ty != ColumnType::Timestamp {
                    return Err(format!(
                        "a day, a week or a month is taken from a timestamp, this is {}",
                        inner.ty.ty.sql()
                    ));
                }
                if !is_time_zone(time_zone) {
                    return Err(format!(
                        "`{time_zone}` is not a time zone of the IANA database (`Europe/Paris`, `America/New_York`, `UTC`)"
                    ));
                }
                Ok(SqlTyped {
                    ty: SqlTy::new(ColumnType::String, inner.ty.nullable),
                    node: SqlNode::Bucket {
                        expr: Box::new(inner),
                        unit: *unit,
                        time_zone,
                    },
                })
            }
        }
    }
}

/// The type of an aggregate over `of` (absent for a count).
pub fn aggregate_type(func: SqlAggFunc, of: Option<SqlTy>) -> Result<SqlTy, String> {
    match (func, of) {
        (SqlAggFunc::Count, None) => Ok(SqlTy::new(ColumnType::Int64, false)),
        (SqlAggFunc::Count, Some(_)) => {
            Err("a count counts rows: leave `expr` out (a `filter` keeps some of them), or use `countDistinct` to count the different values".into())
        }
        (SqlAggFunc::CountDistinct, Some(_)) => Ok(SqlTy::new(ColumnType::Int64, false)),
        (f, None) => Err(format!("`{}` needs a value (`expr`)", f.sql())),
        (SqlAggFunc::Sum, Some(t)) if is_numeric(t.ty) => Ok(SqlTy::new(
            match t.ty {
                ColumnType::Int32 | ColumnType::Int64 => ColumnType::Int64,
                _ => ColumnType::Double,
            },
            false,
        )),
        (SqlAggFunc::Avg, Some(t)) if is_numeric(t.ty) => Ok(SqlTy::new(ColumnType::Double, true)),
        (SqlAggFunc::Sum | SqlAggFunc::Avg, Some(t)) => Err(format!(
            "`{}` works on numbers, found {}",
            func.sql(),
            t.ty.sql()
        )),
        (SqlAggFunc::Min | SqlAggFunc::Max, Some(t))
            if matches!(t.ty, ColumnType::Bool | ColumnType::Jsonb) =>
        {
            Err(format!("{} has no smallest nor largest value", t.ty.sql()))
        }
        (SqlAggFunc::Min | SqlAggFunc::Max, Some(t)) => Ok(SqlTy::new(t.ty, true)),
    }
}

/// Where a field of the row comes from.
#[derive(Debug, Clone, Copy)]
pub enum SqlSource<'a> {
    Column {
        table: &'a Table,
        column: &'a Column,
        /// The table is the right side of a left join.
        left: bool,
    },
    Computed(&'a SqlComputed),
    Aggregate(&'a SqlAggregate),
}

/// One value a select reads, and the path of the field it fills (`supplier.code`): also its name in the statement.
#[derive(Debug, Clone)]
pub struct SqlLeaf<'a> {
    pub path: String,
    pub source: SqlSource<'a>,
}

impl SqlLeaf<'_> {
    /// The last segment of the path: the field in its schema.
    pub fn name(&self) -> &str {
        self.path.rsplit('.').next().unwrap_or(&self.path)
    }
}

impl Service {
    /// The table and column a name stands for in what `read` reads.
    pub fn sql_resolver<'a>(&'a self, read: &SqlRead<'a>) -> Box<SqlResolver<'a>> {
        let (table, joins) = (read.table, read.joins);
        Box::new(move |name| self.sql_column(table, joins, name))
    }

    /// Every value `read` reads, in order: the columns, the computed fields, the aggregates.
    pub fn sql_leaves<'a>(&'a self, read: &SqlRead<'a>) -> Vec<SqlLeaf<'a>> {
        let left_joined = |table: &Table| {
            read.joins
                .iter()
                .any(|j| j.table == table.name && j.kind == SqlJoinKind::Left)
        };
        let mut out: Vec<SqlLeaf<'a>> = self
            .sql_out_columns(read.table, read.joins, read.columns, read.column_as)
            .into_iter()
            .map(|o| SqlLeaf {
                path: o.field,
                source: SqlSource::Column {
                    table: o.table,
                    column: o.column,
                    left: left_joined(o.table),
                },
            })
            .collect();
        out.extend(read.computed.iter().map(|c| SqlLeaf {
            path: c.field.clone(),
            source: SqlSource::Computed(c),
        }));
        out.extend(read.aggregates.iter().map(|a| SqlLeaf {
            path: a.field.clone(),
            source: SqlSource::Aggregate(a),
        }));
        out
    }
}

/// What a sort key of a select names.
#[derive(Debug, Clone, Copy)]
pub enum SqlSortKey<'a> {
    Column(&'a Table, &'a Column),
    /// A computed field or an aggregate per row, sorted on under the name the select gives it.
    Field(&'a str),
}

impl Service {
    /// What the sort key `name` of `read` stands for: a column first, a value the select computes otherwise.
    pub fn sql_sort_key<'a>(&'a self, read: &SqlRead<'a>, name: &str) -> Option<SqlSortKey<'a>> {
        if let Some((table, column, _)) = self.sql_column(read.table, read.joins, name) {
            return Some(SqlSortKey::Column(table, column));
        }
        let computed = read.computed.iter().map(|c| c.field.as_str());
        computed
            .chain(read.aggregates.iter().map(|a| a.field.as_str()))
            .find(|f| *f == name)
            .map(SqlSortKey::Field)
    }
}

/// The name of the table that stands for the computed fields and aggregates of a select inside its `filter`.
pub const SQL_FIELD_TABLE: &str = "__field";

impl Service {
    /// The computed fields and aggregates of `read`, as the columns a `filter` can name. One that cannot be typed is
    /// left out (the validator says why where it is written).
    pub fn sql_filter_fields(&self, project: &Project, scope: &Scope, read: &SqlRead) -> Table {
        let mut fields = Table {
            name: SQL_FIELD_TABLE.to_string(),
            columns: Vec::new(),
            uniques: Vec::new(),
            indexes: Vec::new(),
            foreign_keys: Vec::new(),
            tenant_column: None,
            soft_delete: false,
            renamed_from: Vec::new(),
            dropped_columns: Vec::new(),
            dropped_indexes: Vec::new(),
            graphql_roles: Default::default(),
        };
        let mut push = |name: &str, ty: SqlTy| {
            let mut column = Column::new(name, ty.ty);
            column.nullable = ty.nullable;
            fields.columns.push(column);
        };
        let resolve = self.sql_resolver(read);
        for c in read.computed {
            let typer = SqlTyper {
                project,
                scope,
                resolve: &*resolve,
            };
            if let Ok(t) = typer.typed(&c.expr, None) {
                push(&c.field, t.ty);
            }
        }
        for a in read.aggregates {
            let resolve = aggregate_resolver(self, a);
            let typer = SqlTyper {
                project,
                scope,
                resolve: &*resolve,
            };
            let of = a.expr.as_ref().map(|e| typer.typed(e, None)).transpose();
            if let Ok(ty) = of.and_then(|of| aggregate_type(a.func, of.map(|t| t.ty))) {
                push(&a.field, ty);
            }
        }
        fields
    }

    /// What a name stands for in the `filter` of `read`: a column of the query, or one of `fields`. A name that is both
    /// stands for neither.
    pub fn sql_filter_resolver<'a>(
        &'a self,
        read: &SqlRead<'a>,
        fields: &'a Table,
    ) -> Box<SqlResolver<'a>> {
        let columns = self.sql_resolver(read);
        Box::new(move |name| match (columns(name), fields.column(name)) {
            (Some(_), Some(_)) => None,
            (None, Some(field)) => Some((fields, field, false)),
            (column, None) => column,
        })
    }
}

/// The table whose absence makes a nested object null: the left-joined table that gives the first column directly
/// under `prefix` (`supplier.` for the field `supplier`). `None`: the object is always there.
pub fn nested_anchor<'a>(
    read: &SqlRead<'a>,
    leaves: &[SqlLeaf<'a>],
    prefix: &str,
) -> Option<&'a SqlJoin> {
    let first = leaves.iter().find_map(|l| {
        let rest = l.path.strip_prefix(prefix)?;
        match l.source {
            SqlSource::Column { table, left, .. } if !rest.contains('.') => Some((table, left)),
            _ => None,
        }
    })?;
    let (table, left) = first;
    if !left {
        return None;
    }
    read.joins.iter().find(|j| j.table == table.name)
}

/// The resolver of an aggregate: the columns of its own table only.
pub fn aggregate_resolver<'a>(service: &'a Service, agg: &'a SqlAggregate) -> Box<SqlResolver<'a>> {
    Box::new(move |name| service.sql_column(&agg.table, &[], name))
}
