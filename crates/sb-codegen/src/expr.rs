//! Lowers editor expressions to Rust code.
//!
//! Everything here assumes the project passed validation; failures are reported as
//! [`CodegenError::Internal`] rather than panics so the UI can still show them.

use sb_model::typing::{
    Adapt, Literal, ResolvedPath, Scope, TemplatePart, TypeRef, coerce_literal, expr_type,
    infer_literal, parse_template, resolve_path,
};
use sb_model::{Assignment, CmpOp, Condition, Expr, FieldType, Func, LogLevel, Project};

use crate::CodegenError;

fn internal<T>(msg: impl Into<String>) -> Result<T, CodegenError> {
    Err(CodegenError::Internal(msg.into()))
}

/// Rust type of a plain scalar (used by `Let`).
pub fn rust_scalar(ty: &FieldType) -> &'static str {
    match ty {
        FieldType::String | FieldType::Uuid | FieldType::Json => "String",
        FieldType::Bool => "bool",
        FieldType::Int32 => "i32",
        FieldType::Int64 => "i64",
        FieldType::Float => "f32",
        FieldType::Double => "f64",
        _ => "()",
    }
}

/// Rust type of a variable declared by a Let step: a scalar, or a schema (`pb::OrderView`),
/// alone, optional (`Option<..>`) or a list (`Vec<..>`).
pub fn rust_let_type(ty: &FieldType, optional: bool, repeated: bool) -> String {
    let base = match ty {
        FieldType::Message { name } => format!("pb::{name}"),
        FieldType::Map { value } => {
            format!("std::collections::BTreeMap<String, {}>", rust_scalar(value))
        }
        other => rust_scalar(other).to_string(),
    };
    match (optional, repeated) {
        (_, true) => format!("Vec<{base}>"),
        (true, false) => format!("Option<{base}>"),
        (false, false) => base,
    }
}

/// Expression reading a variable or a (nested) field, as an owned value whose Rust type
/// is the declared type of the last field.
///
/// Message fields are `Option<Msg>` in prost, so walking through one yields `None`, and
/// therefore the default value for scalars, when the intermediate message is absent.
pub fn path_code(rp: &ResolvedPath) -> String {
    let var = &rp.var;
    // A number or a bool is copied by reading it: no `.clone()`.
    let copied = if is_copy(&rp.ty) { "" } else { ".clone()" };
    let Some((last, middle)) = rp.hops.split_last() else {
        return format!("{var}{copied}");
    };
    let Some((first, rest)) = middle.split_first() else {
        return format!("{var}.{}{copied}", last.name);
    };
    let mut code = format!("{var}.{}.as_ref()", first.name);
    for hop in rest {
        code.push_str(&format!(".and_then(|m| m.{}.as_ref())", hop.name));
    }
    let last_ty = TypeRef::of_field(last);
    if last_ty.is_message() && !last_ty.repeated || last_ty.optional {
        code.push_str(&format!(".and_then(|m| m.{}.clone())", last.name));
    } else {
        code.push_str(&format!(
            ".map(|m| m.{}.clone()).unwrap_or_default()",
            last.name
        ));
    }
    code
}

/// Whether a value of this type is `Copy` in Rust: a number or a bool, optional or not, but not a list.
fn is_copy(t: &TypeRef) -> bool {
    !t.repeated
        && matches!(
            t.ty,
            FieldType::Bool
                | FieldType::Int32
                | FieldType::Int64
                | FieldType::Float
                | FieldType::Double
        )
}

/// Whether `code` is one operand as it stands (a name, a field, a call, a literal, something in parentheses), so that a
/// method call, a cast or an operator can be put next to it without parentheses. Conservative: what it is unsure of is not.
pub fn is_atomic(code: &str) -> bool {
    let chars: Vec<char> = code.trim().chars().collect();
    // A prefix operator binds looser than a method call: `-1.abs()` is `-(1.abs())`.
    if chars.is_empty() || matches!(chars[0], '-' | '!' | '&' | '*' | '|') || code.contains("r#\"")
    {
        return false;
    }
    let mut depth = 0_i32;
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '"' => {
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    if chars[i] == '\\' {
                        i += 1;
                    }
                    i += 1;
                }
                if i >= chars.len() {
                    return false;
                }
            }
            '\'' => return false,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ if depth > 0 => {}
            c if c.is_alphanumeric() || matches!(c, '_' | '.' | ':' | '?') => {}
            // A macro: `format!(..)`, `vec![..]`.
            '!' if matches!(chars.get(i + 1), Some('(' | '[' | '{')) => {}
            _ => return false,
        }
        i += 1;
    }
    depth == 0
}

/// `code` as one operand: as it is when it already is one, in parentheses otherwise.
pub fn grouped(code: &str) -> String {
    let code = code.trim();
    if is_atomic(code) {
        code.to_string()
    } else {
        format!("({code})")
    }
}

/// The place a copy was taken of (`claims.sub.clone()` -> `claims.sub`), for a use that only reads it: a borrow, a method
/// that takes `&self`, a comparison. Anything else is kept as it is (a temporary, borrowed just as well).
pub fn place(code: &str) -> &str {
    let code = code.trim();
    match code.strip_suffix(".clone()") {
        Some(base)
            if !base.is_empty()
                && base.split('.').all(|part| {
                    part.chars()
                        .next()
                        .is_some_and(|c| c.is_alphabetic() || c == '_')
                        && part.chars().all(|c| c.is_alphanumeric() || c == '_')
                }) =>
        {
            base
        }
        _ => code,
    }
}

/// A shared borrow of a value: `&claims.sub` rather than `&(claims.sub.clone())`.
pub fn by_ref(code: &str) -> String {
    format!("&{}", grouped(place(code)))
}

/// The receiver of a method that takes `&self` (`trim`, `len`, `is_some`...): the value itself, without a copy.
pub fn receiver(code: &str) -> String {
    grouped(place(code))
}

pub fn literal_code(lit: &Literal, to: &TypeRef) -> String {
    let code = match lit {
        Literal::None => return "None".to_string(),
        Literal::List(items) => {
            let item = TypeRef::scalar(to.ty.clone());
            let items: Vec<String> = items.iter().map(|i| literal_code(i, &item)).collect();
            return format!("vec![{}]", items.join(", "));
        }
        Literal::Str(s) => format!("{s:?}.to_string()"),
        Literal::Int(i) => i.to_string(),
        Literal::Float(f) => format!("{f:?}"),
        Literal::Bool(b) => b.to_string(),
    };
    if to.optional {
        format!("Some({code})")
    } else {
        code
    }
}

/// Code for `expr` assigned to a field/variable of type `to`.
pub fn lower(
    project: &Project,
    scope: &Scope,
    expr: &Expr,
    to: &TypeRef,
) -> Result<String, CodegenError> {
    match expr {
        Expr::Path { path } => {
            let rp = resolve_path(project, scope, path).map_err(CodegenError::Internal)?;
            let code = path_code(&rp);
            match rp.adapt_to(to) {
                Some(Adapt::Identity) => Ok(code),
                Some(Adapt::WrapSome) => Ok(format!("Some({code})")),
                None => internal(format!("`{path}` ({}) cannot fill a {to}", rp.ty)),
            }
        }
        Expr::Literal { value } => {
            let lit = coerce_literal(value, to).map_err(CodegenError::Internal)?;
            Ok(literal_code(&lit, to))
        }
        Expr::Raw { code } => Ok(code.trim().to_string()),
        Expr::Now => internal("`now()` only exists in an SQL step"),
        // The field of a schema that holds another one is an `Option` in the generated code.
        Expr::Object { schema, fields } => Ok(format!(
            "Some({})",
            struct_literal(project, scope, schema, fields)?
        )),
        Expr::Template { .. } | Expr::Call { .. } => {
            let got = expr_type(project, scope, expr, Some(to))
                .map_err(CodegenError::Internal)?
                .ok_or_else(|| CodegenError::Internal("untyped operation".into()))?;
            let code = typed_code(project, scope, expr, &got)?;
            if to.accepts(&got) {
                Ok(code)
            } else if to.optional && !to.repeated && to.ty.assignable_from(&got.ty) {
                Ok(format!("Some({code})"))
            } else {
                internal(format!("a {got} cannot fill a {to}"))
            }
        }
    }
}

/// Code for `expr` as the value of a variable of type `to`. A schema variable holds the schema itself, where a field
/// of that type holds an `Option` of it: an object is written bare, a field read is its value or the default.
pub fn lower_bare(
    project: &Project,
    scope: &Scope,
    expr: &Expr,
    to: &TypeRef,
) -> Result<String, CodegenError> {
    if !to.is_message() || to.repeated {
        return lower(project, scope, expr, to);
    }
    match expr {
        Expr::Object { schema, fields } => struct_literal(project, scope, schema, fields),
        Expr::Path { path } => {
            let rp = resolve_path(project, scope, path).map_err(CodegenError::Internal)?;
            if rp.ty != *to {
                return internal(format!("`{path}` ({}) cannot fill a {to}", rp.ty));
            }
            let code = path_code(&rp);
            Ok(if rp.is_bare_message() {
                code
            } else {
                format!("{code}.unwrap_or_default()")
            })
        }
        _ => lower(project, scope, expr, to),
    }
}

/// The code of a template or an operation, a value of type `ty` (what `expr_type` found).
fn typed_code(
    project: &Project,
    scope: &Scope,
    expr: &Expr,
    ty: &TypeRef,
) -> Result<String, CodegenError> {
    match expr {
        Expr::Template { template } => template_code(project, scope, template),
        Expr::Call { func, args } => call_code(project, scope, *func, args, ty),
        _ => lower(project, scope, expr, ty),
    }
}

/// `format!("Order {} paid", id)`: every hole is a plain value.
fn template_code(project: &Project, scope: &Scope, template: &str) -> Result<String, CodegenError> {
    let mut fmt = String::new();
    let mut args = String::new();
    for part in parse_template(template).map_err(CodegenError::Internal)? {
        match part {
            TemplatePart::Text(t) => {
                let escaped = format!("{t:?}");
                let inner = &escaped[1..escaped.len() - 1];
                fmt.push_str(&inner.replace('{', "{{").replace('}', "}}"));
            }
            TemplatePart::Path(p) => {
                let rp = resolve_path(project, scope, &p).map_err(CodegenError::Internal)?;
                fmt.push_str("{}");
                // `format!` borrows its arguments: no copy.
                args.push_str(&format!(", {}", place(&path_code(&rp))));
            }
        }
    }
    Ok(format!("format!(\"{fmt}\"{args})"))
}

fn call_code(
    project: &Project,
    scope: &Scope,
    func: Func,
    args: &[Expr],
    ty: &TypeRef,
) -> Result<String, CodegenError> {
    use Func::*;
    let text = TypeRef::scalar(FieldType::String);
    let text_list = TypeRef {
        repeated: true,
        ..text.clone()
    };
    // Code of argument `i` as a value of type `t`.
    let arg = |i: usize, t: &TypeRef| lower(project, scope, &args[i], t);
    let rust = rust_scalar(&ty.ty);
    let is_int = matches!(ty.ty, FieldType::Int32 | FieldType::Int64);
    Ok(match func {
        Concat => {
            let parts = (0..args.len())
                .map(|i| arg(i, &text))
                .collect::<Result<Vec<_>, _>>()?;
            format!("[{}].concat()", parts.join(", "))
        }
        Lower => format!("{}.to_lowercase()", receiver(&arg(0, &text)?)),
        Upper => format!("{}.to_uppercase()", receiver(&arg(0, &text)?)),
        Trim => format!("{}.trim().to_string()", receiver(&arg(0, &text)?)),
        SanitizeHtml => format!("eda_runtime::html::sanitize({})", by_ref(&arg(0, &text)?)),
        Length => format!("{}.chars().count() as i64", receiver(&arg(0, &text)?)),
        Contains | StartsWith | EndsWith => {
            let method = match func {
                Contains => "contains",
                StartsWith => "starts_with",
                _ => "ends_with",
            };
            format!(
                "{}.{method}({}.as_str())",
                receiver(&arg(0, &text)?),
                receiver(&arg(1, &text)?)
            )
        }
        Replace => format!(
            "{}.replace({}.as_str(), {}.as_str())",
            receiver(&arg(0, &text)?),
            receiver(&arg(1, &text)?),
            receiver(&arg(2, &text)?)
        ),
        Split => format!(
            "{}.split({}.as_str()).map(str::to_string).collect::<Vec<String>>()",
            receiver(&arg(0, &text)?),
            receiver(&arg(1, &text)?)
        ),
        Join => format!(
            "{}.join({}.as_str())",
            receiver(&arg(0, &text_list)?),
            receiver(&arg(1, &text)?)
        ),
        Add | Sub | Mul | Div | Rem | Min | Max => {
            let (a, b) = (arg(0, ty)?, arg(1, ty)?);
            match (func, is_int) {
                (Min | Max, _) => {
                    let f = if func == Min { "min" } else { "max" };
                    if is_int {
                        format!("std::cmp::{f}({a}, {b})")
                    } else {
                        format!("{rust}::{f}({a}, {b})")
                    }
                }
                (_, true) => {
                    let method = match func {
                        Add => "checked_add",
                        Sub => "checked_sub",
                        Mul => "checked_mul",
                        Div => "checked_div",
                        _ => "checked_rem",
                    };
                    format!(
                        "eda_runtime::logic::checked({rust}::{method}({a}, {b}), {:?})?",
                        func.name()
                    )
                }
                (_, false) => {
                    let op = match func {
                        Add => "+",
                        Sub => "-",
                        Mul => "*",
                        _ => "/",
                    };
                    format!("({} {op} {})", grouped(&a), grouped(&b))
                }
            }
        }
        Round | Floor | Ceil => {
            let f = match func {
                Round => "round",
                Floor => "floor",
                _ => "ceil",
            };
            let float = TypeRef::scalar(FieldType::Double);
            format!(
                "eda_runtime::logic::f64_to_i64(({} as f64).{f}())?",
                grouped(&arg(0, &float)?)
            )
        }
        ToInt32 | ToInt64 | ToDouble | ToText => {
            let from = typed(project, scope, &args[0])?;
            let a = arg(0, &from)?;
            let from_float = matches!(from.ty, FieldType::Float | FieldType::Double);
            match func {
                ToText => format!("{}.to_string()", receiver(&a)),
                ToDouble => format!("{} as f64", grouped(&a)),
                ToInt64 if from_float => {
                    format!("eda_runtime::logic::f64_to_i64({} as f64)?", grouped(&a))
                }
                ToInt64 => format!("i64::from({a})"),
                _ if from_float => format!(
                    "eda_runtime::logic::int::<i32>(eda_runtime::logic::f64_to_i64({} as f64)?)?",
                    grouped(&a)
                ),
                _ if from.ty == FieldType::Int32 => a,
                _ => format!("eda_runtime::logic::int::<i32>({a})?"),
            }
        }
        ParseInt64 => format!("{}.trim().parse::<i64>().ok()", receiver(&arg(0, &text)?)),
        ParseDouble => format!(
            "{}.trim().parse::<f64>().ok().filter(|v| v.is_finite())",
            receiver(&arg(0, &text)?)
        ),
        Default => {
            let optional = TypeRef {
                optional: true,
                ..ty.clone()
            };
            format!(
                "{}.unwrap_or_else(|| {})",
                grouped(&arg(0, &optional)?),
                arg(1, ty)?
            )
        }
        NewUuid => "eda_runtime::logic::new_uuid()".to_string(),
        NewUuidV7 => "eda_runtime::logic::new_uuid_v7()".to_string(),
        ShortId => format!(
            "eda_runtime::short_id::encode({})?",
            arg(0, &TypeRef::scalar(FieldType::Int64))?
        ),
        NowSeconds => "eda_runtime::time_zone::now_seconds()".to_string(),
        LocalDate | LocalTime | StartOfDay => {
            let function = match func {
                LocalDate => "local_date",
                LocalTime => "local_time",
                _ => "start_of_day",
            };
            format!(
                "eda_runtime::time_zone::{function}({}, {})?",
                arg(0, &TypeRef::scalar(FieldType::Int64))?,
                by_ref(&arg(1, &text)?)
            )
        }
        FormatDateTime => format!(
            "eda_runtime::time_zone::format_date_time({}, {}, {})?",
            arg(0, &TypeRef::scalar(FieldType::Int64))?,
            by_ref(&arg(1, &text)?),
            by_ref(&arg(2, &text)?)
        ),
        AddDays | AddMonths => {
            let function = if func == AddDays {
                "add_days"
            } else {
                "add_months"
            };
            let int = TypeRef::scalar(FieldType::Int64);
            format!(
                "eda_runtime::time_zone::{function}({}, {}, {})?",
                arg(0, &int)?,
                arg(1, &int)?,
                by_ref(&arg(2, &text)?)
            )
        }
        ParseLocal => format!(
            "eda_runtime::time_zone::parse_local({}, {})?",
            by_ref(&arg(0, &text)?),
            by_ref(&arg(1, &text)?)
        ),
        FromShortId => format!("eda_runtime::short_id::decode({})", by_ref(&arg(0, &text)?)),
        ListLength => {
            let from = typed(project, scope, &args[0])?;
            format!("{}.len() as i64", receiver(&arg(0, &from)?))
        }
        PageCount => {
            let int = TypeRef::scalar(FieldType::Int64);
            format!(
                "eda_runtime::logic::page_count({}, {})",
                arg(0, &int)?,
                arg(1, &int)?
            )
        }
        FormatNumber => {
            let from = typed(project, scope, &args[0])?;
            let value = arg(0, &from)?;
            format!(
                "eda_runtime::logic::format_number({}, {}, {})",
                if from.ty == FieldType::Double {
                    value
                } else {
                    format!("{} as f64", grouped(&value))
                },
                arg(1, &TypeRef::scalar(FieldType::Int64))?,
                by_ref(&arg(2, &text)?)
            )
        }
        FormatCents => format!(
            "eda_runtime::logic::format_cents({}, {})",
            arg(0, &TypeRef::scalar(FieldType::Int64))?,
            by_ref(&arg(1, &text)?)
        ),
        Eq | Ne | Lt | Lte | Gt | Gte => {
            // Both sides are read as one type; Rust that the editor cannot see into is written as it is.
            let side = sb_model::typing::comparison_type(project, scope, args)
                .map_err(CodegenError::Internal)?
                .unwrap_or_else(|| text.clone());
            let op = match func {
                Eq => "==",
                Ne => "!=",
                Lt => "<",
                Lte => "<=",
                Gt => ">",
                _ => ">=",
            };
            format!(
                "({} {op} {})",
                grouped(&arg(0, &side)?),
                grouped(&arg(1, &side)?)
            )
        }
        And | Or => {
            let flag = TypeRef::scalar(FieldType::Bool);
            let parts = (0..args.len())
                .map(|i| arg(i, &flag).map(|a| grouped(&a)))
                .collect::<Result<Vec<_>, _>>()?;
            format!(
                "({})",
                parts.join(if func == And { " && " } else { " || " })
            )
        }
        Not => format!("!{}", grouped(&arg(0, &TypeRef::scalar(FieldType::Bool))?)),
        At => {
            let from = typed(project, scope, &args[0])?;
            format!(
                "{}.get(usize::try_from({}).unwrap_or(usize::MAX)).cloned()",
                receiver(&arg(0, &from)?),
                arg(1, &TypeRef::scalar(FieldType::Int64))?
            )
        }
        PadLeft => format!(
            "eda_runtime::logic::pad_left({}, {}, {})",
            by_ref(&arg(0, &text)?),
            arg(1, &TypeRef::scalar(FieldType::Int64))?,
            by_ref(&arg(2, &text)?)
        ),
    })
}

/// `pb::Message { field: value, ..Default::default() }`
pub fn struct_literal(
    project: &Project,
    scope: &Scope,
    message: &str,
    assignments: &[Assignment],
) -> Result<String, CodegenError> {
    let Some(msg) = project.message(message) else {
        return internal(format!("unknown message `{message}`"));
    };
    let mut out = format!("pb::{message} {{\n");
    for a in assignments {
        let Some(field) = msg.field(&a.field) else {
            return internal(format!("message `{message}` has no field `{}`", a.field));
        };
        let value = lower(project, scope, &a.value, &TypeRef::of_field(field))?;
        // `number` rather than `number: number`.
        if value == a.field {
            out.push_str(&format!("    {value},\n"));
        } else {
            out.push_str(&format!("    {}: {value},\n", a.field));
        }
    }
    out.push_str("    ..Default::default()\n}");
    Ok(out)
}

pub fn condition_code(
    project: &Project,
    scope: &Scope,
    cond: &Condition,
) -> Result<String, CodegenError> {
    match cond {
        Condition::Raw { code } => Ok(code.trim().to_string()),
        Condition::And { conditions } | Condition::Or { conditions } => {
            let and = matches!(cond, Condition::And { .. });
            if conditions.is_empty() {
                return Ok(and.to_string());
            }
            // Each part grouped, the whole not: a caller that puts it next to something else groups it (`grouped`).
            let parts = conditions
                .iter()
                .map(|c| condition_code(project, scope, c).map(|c| grouped(&c)))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(parts.join(if and { " && " } else { " || " }))
        }
        Condition::Not { condition } => Ok(format!(
            "!{}",
            grouped(&condition_code(project, scope, condition)?)
        )),
        Condition::Present { value } | Condition::Absent { value } => {
            let ty = typed(project, scope, value)?;
            let method = if matches!(cond, Condition::Present { .. }) {
                "is_some"
            } else {
                "is_none"
            };
            Ok(format!(
                "{}.{method}()",
                receiver(&lower(project, scope, value, &ty)?)
            ))
        }
        Condition::Empty { value } => {
            let ty = typed(project, scope, value)?;
            Ok(format!(
                "{}.is_empty()",
                receiver(&lower(project, scope, value, &ty)?)
            ))
        }
        Condition::Test { value } => {
            lower(project, scope, value, &TypeRef::scalar(FieldType::Bool))
        }
        Condition::In { value, values } => {
            let ty = match expr_type(project, scope, value, None).map_err(CodegenError::Internal)? {
                Some(t) => t,
                None => match values.first() {
                    Some(v) => typed(project, scope, v)?,
                    None => return Ok("false".into()),
                },
            };
            let items = values
                .iter()
                .map(|v| lower(project, scope, v, &ty))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(format!(
                "[{}].contains({})",
                items.join(", "),
                by_ref(&lower(project, scope, value, &ty)?)
            ))
        }
        Condition::Compare { left, op, right } => {
            let side_type = |e: &Expr| -> Result<Option<TypeRef>, CodegenError> {
                match e {
                    Expr::Path { .. } | Expr::Call { .. } | Expr::Template { .. } => {
                        expr_type(project, scope, e, None).map_err(CodegenError::Internal)
                    }
                    _ => Ok(None),
                }
            };
            let target = match (side_type(left)?, side_type(right)?) {
                (Some(t), _) | (None, Some(t)) => Some(t),
                (None, None) => match left {
                    Expr::Literal { value } => infer_literal(value),
                    _ => None,
                },
            };
            let side = |e: &Expr| -> Result<String, CodegenError> {
                match (e, &target) {
                    (Expr::Raw { code }, _) => Ok(code.trim().to_string()),
                    (e, Some(t)) => lower(project, scope, e, t),
                    (Expr::Literal { value }, None) => {
                        // The other side is raw Rust: use the literal's natural type.
                        let t = infer_literal(value)
                            .ok_or_else(|| CodegenError::Internal("unsupported literal".into()))?;
                        lower(project, scope, e, &t)
                    }
                    (
                        Expr::Path { .. }
                        | Expr::Now
                        | Expr::Call { .. }
                        | Expr::Template { .. }
                        | Expr::Object { .. },
                        None,
                    ) => internal("unresolved comparison side"),
                }
            };
            // `==` and `<` borrow their operands: the values are compared where they are, not copied.
            Ok(format!(
                "{} {} {}",
                grouped(place(&side(left)?)),
                cmp(*op),
                grouped(place(&side(right)?))
            ))
        }
    }
}

/// The type of an expression the editor can see into.
fn typed(project: &Project, scope: &Scope, e: &Expr) -> Result<TypeRef, CodegenError> {
    expr_type(project, scope, e, None)
        .map_err(CodegenError::Internal)?
        .ok_or_else(|| CodegenError::Internal("the type of raw Rust is unknown".into()))
}

fn cmp(op: CmpOp) -> &'static str {
    op.rust()
}

/// `tracing::info!("order {} paid", order_id)`
pub fn log_code(
    project: &Project,
    scope: &Scope,
    level: LogLevel,
    template: &str,
) -> Result<String, CodegenError> {
    let parts = parse_template(template).map_err(CodegenError::Internal)?;
    let mut fmt = String::new();
    let mut args = Vec::new();
    for part in parts {
        match part {
            TemplatePart::Text(t) => {
                // Debug-format for Rust escaping, strip the quotes, then escape braces.
                let escaped = format!("{t:?}");
                let inner = &escaped[1..escaped.len() - 1];
                fmt.push_str(&inner.replace('{', "{{").replace('}', "}}"));
            }
            TemplatePart::Path(p) => {
                let rp = resolve_path(project, scope, &p).map_err(CodegenError::Internal)?;
                fmt.push_str(if rp.ty.is_simple_scalar() {
                    "{}"
                } else {
                    "{:?}"
                });
                args.push(place(&path_code(&rp)).to_string());
            }
        }
    }
    let level = match level {
        LogLevel::Debug => "debug",
        LogLevel::Info => "info",
        LogLevel::Warn => "warn",
        LogLevel::Error => "error",
    };
    let args = args.iter().map(|a| format!(", {a}")).collect::<String>();
    Ok(format!("tracing::{level}!(\"{fmt}\"{args});"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sb_model::sample;

    fn orders_scope() -> (Project, Scope) {
        (sample::orders(), Scope::with_input("CreateOrderRequest"))
    }

    #[test]
    fn path_codes() {
        let (p, scope) = orders_scope();
        let code = |path: &str| path_code(&resolve_path(&p, &scope, path).unwrap());
        assert_eq!(code("input"), "input.clone()");
        assert_eq!(code("input.amount"), "input.amount");
        assert_eq!(code("input.customer"), "input.customer.clone()");
        assert_eq!(
            code("input.customer.name"),
            "input.customer.as_ref().map(|m| m.name.clone()).unwrap_or_default()"
        );
    }

    #[test]
    fn nested_message_path_keeps_option() {
        // Message -> message -> message field stays an Option.
        use sb_model::{Field, Message};
        let mut p = Project::new("x");
        let m = |name: &str, f: Field| Message {
            kind: Default::default(),
            name: name.into(),
            fields: vec![f],
        };
        let msg = |n: &str| FieldType::Message { name: n.into() };
        p.messages = vec![
            m("A", Field::new("b", msg("B"))),
            m("B", Field::new("c", msg("C"))),
            m("C", Field::new("v", FieldType::Int32)),
        ];
        let scope = Scope::with_input("A");
        let rp = resolve_path(&p, &scope, "input.b.c").unwrap();
        assert_eq!(path_code(&rp), "input.b.as_ref().and_then(|m| m.c.clone())");
        let rp = resolve_path(&p, &scope, "input.b.c.v").unwrap();
        assert_eq!(
            path_code(&rp),
            "input.b.as_ref().and_then(|m| m.c.as_ref()).map(|m| m.v.clone()).unwrap_or_default()"
        );
    }

    #[test]
    fn lowering_wraps_and_literals() {
        let (p, scope) = orders_scope();
        let note = TypeRef {
            optional: true,
            ..TypeRef::scalar(FieldType::String)
        };
        let path = Expr::Path {
            path: "input.customer.name".into(),
        };
        assert_eq!(
            lower(&p, &scope, &path, &note).unwrap(),
            "Some(input.customer.as_ref().map(|m| m.name.clone()).unwrap_or_default())"
        );
        let lit = Expr::Literal {
            value: "a\"b".into(),
        };
        assert_eq!(
            lower(&p, &scope, &lit, &TypeRef::scalar(FieldType::String)).unwrap(),
            "\"a\\\"b\".to_string()"
        );
        let whole = Expr::Path {
            path: "input".into(),
        };
        assert_eq!(
            lower(&p, &scope, &whole, &TypeRef::message("CreateOrderRequest")).unwrap(),
            "Some(input.clone())"
        );
        let float = Expr::Literal { value: 2.into() };
        assert_eq!(
            lower(&p, &scope, &float, &TypeRef::scalar(FieldType::Double)).unwrap(),
            "2.0"
        );
    }

    #[test]
    fn lowering_optional_and_list_literals() {
        let (p, scope) = orders_scope();
        let lit = |v: serde_json::Value| Expr::Literal { value: v };
        let optional = TypeRef {
            optional: true,
            ..TypeRef::scalar(FieldType::Int32)
        };
        assert_eq!(
            lower(&p, &scope, &lit(serde_json::Value::Null), &optional).unwrap(),
            "None"
        );
        assert_eq!(
            lower(&p, &scope, &lit(3.into()), &optional).unwrap(),
            "Some(3)"
        );
        let list = TypeRef {
            repeated: true,
            ..TypeRef::scalar(FieldType::String)
        };
        assert_eq!(
            lower(&p, &scope, &lit(serde_json::json!(["a", "b"])), &list).unwrap(),
            "vec![\"a\".to_string(), \"b\".to_string()]"
        );
        assert_eq!(
            lower(&p, &scope, &lit(serde_json::json!([])), &list).unwrap(),
            "vec![]"
        );
        assert_eq!(rust_let_type(&FieldType::Uuid, false, false), "String");
        assert_eq!(rust_let_type(&FieldType::Int64, true, false), "Option<i64>");
        assert_eq!(
            rust_let_type(&FieldType::Message { name: "M".into() }, false, true),
            "Vec<pb::M>"
        );
    }

    #[test]
    fn parentheses_only_where_an_operator_could_split_the_value() {
        for atomic in [
            "x",
            "claims.sub",
            "input.code.trim().to_string()",
            "format!(\"a {} b\", x)",
            "\"two words\".to_string()",
            "(a + b)",
            "foo()?",
            "vec![1, 2]",
            "pb::X::default()",
        ] {
            assert!(is_atomic(atomic), "{atomic}");
            assert_eq!(grouped(atomic), atomic);
        }
        for split in [
            "-1",
            "!ok",
            "&x",
            "a + b",
            "n as i64",
            "(a) + (b)",
            "x::<i32>(1) < 2",
            "'a'",
        ] {
            assert!(!is_atomic(split), "{split}");
            assert_eq!(grouped(split), format!("({split})"));
        }
        // Only a copy of a variable or a field is read in place; a computed value stays as it is.
        assert_eq!(place("claims.sub.clone()"), "claims.sub");
        assert_eq!(place("ok"), "ok");
        assert_eq!(
            place("x.a.as_ref().map(|m| m.v.clone()).unwrap_or_default()"),
            "x.a.as_ref().map(|m| m.v.clone()).unwrap_or_default()"
        );
        assert_eq!(place("f(x).clone()"), "f(x).clone()");
        assert_eq!(by_ref("user.secret_sealed.clone()"), "&user.secret_sealed");
        assert_eq!(by_ref("a + b"), "&(a + b)");
        assert_eq!(receiver("-1"), "(-1)");
    }

    #[test]
    fn log_escapes_braces_and_quotes() {
        let (p, scope) = orders_scope();
        let code = log_code(
            &p,
            &scope,
            LogLevel::Warn,
            "say \"hi\" {{x}} {input.amount} / {input.customer}",
        )
        .unwrap();
        assert_eq!(
            code,
            "tracing::warn!(\"say \\\"hi\\\" {{x}} {} / {:?}\", input.amount, input.customer);"
        );
    }

    #[test]
    fn comparison() {
        let (p, mut scope) = orders_scope();
        scope.bind("ok", TypeRef::scalar(FieldType::Bool));
        let cond = Condition::Compare {
            left: Expr::Path { path: "ok".into() },
            op: CmpOp::Eq,
            right: Expr::Literal { value: true.into() },
        };
        assert_eq!(condition_code(&p, &scope, &cond).unwrap(), "ok == true");
        let cond = Condition::Compare {
            left: Expr::Raw { code: "x".into() },
            op: CmpOp::Gt,
            right: Expr::Literal { value: 3.into() },
        };
        assert_eq!(condition_code(&p, &scope, &cond).unwrap(), "x > 3");
    }

    fn path(p: &str) -> Expr {
        Expr::Path { path: p.into() }
    }

    fn lit(v: impl Into<serde_json::Value>) -> Expr {
        Expr::Literal { value: v.into() }
    }

    fn call(func: Func, args: Vec<Expr>) -> Expr {
        Expr::Call { func, args }
    }

    #[test]
    fn integer_arithmetic_is_checked_and_floats_are_plain() {
        let (p, scope) = orders_scope();
        let int = TypeRef::scalar(FieldType::Int64);
        let add = call(Func::Add, vec![path("input.amount"), lit(5)]);
        assert_eq!(
            lower(&p, &scope, &add, &int).unwrap(),
            "eda_runtime::logic::checked(i64::checked_add(input.amount, 5), \"add\")?"
        );
        let div = call(Func::Div, vec![path("input.amount"), lit(0)]);
        assert!(
            lower(&p, &scope, &div, &int)
                .unwrap()
                .contains("checked_div(input.amount, 0)")
        );
        let double = TypeRef::scalar(FieldType::Double);
        let mul = call(Func::Mul, vec![lit(1.5), lit(2.0)]);
        assert_eq!(lower(&p, &scope, &mul, &double).unwrap(), "(1.5 * 2.0)");
        let min = call(Func::Min, vec![path("input.amount"), lit(10)]);
        assert_eq!(
            lower(&p, &scope, &min, &int).unwrap(),
            "std::cmp::min(input.amount, 10)"
        );
    }

    #[test]
    fn comparisons_are_plain_rust_and_an_element_may_be_absent() {
        let (p, scope) = orders_scope();
        let flag = TypeRef::scalar(FieldType::Bool);
        let positive = call(Func::Gt, vec![path("input.amount"), lit(0)]);
        assert_eq!(
            lower(&p, &scope, &positive, &flag).unwrap(),
            "(input.amount > 0)"
        );
        let both = call(
            Func::And,
            vec![positive.clone(), call(Func::Not, vec![positive])],
        );
        assert_eq!(
            lower(&p, &scope, &both, &flag).unwrap(),
            "((input.amount > 0) && (!(input.amount > 0)))"
        );
        let text = TypeRef::scalar(FieldType::String);
        let first = call(Func::At, vec![path("input.items"), lit(0)]);
        let or_empty = call(Func::Default, vec![first, lit("")]);
        let code = lower(&p, &scope, &or_empty, &text).unwrap();
        assert!(
            code.contains("input.items.get(usize::try_from(0).unwrap_or(usize::MAX)).cloned()"),
            "{code}"
        );
        let padded = call(
            Func::PadLeft,
            vec![
                call(Func::ToText, vec![path("input.amount")]),
                lit(4),
                lit("0"),
            ],
        );
        let code = lower(&p, &scope, &padded, &text).unwrap();
        assert!(
            code.starts_with("eda_runtime::logic::pad_left(&input.amount.to_string(), 4, "),
            "{code}"
        );
    }

    #[test]
    fn conversions_and_text_go_through_the_runtime_or_std() {
        let (p, scope) = orders_scope();
        let int32 = TypeRef::scalar(FieldType::Int32);
        let to = call(Func::ToInt32, vec![path("input.amount")]);
        assert_eq!(
            lower(&p, &scope, &to, &int32).unwrap(),
            "eda_runtime::logic::int::<i32>(input.amount)?"
        );
        let text = TypeRef::scalar(FieldType::String);
        let t = Expr::Template {
            template: "n={input.amount} {{ok}}".into(),
        };
        assert_eq!(
            lower(&p, &scope, &t, &text).unwrap(),
            "format!(\"n={} {{ok}}\", input.amount)"
        );
        let up = call(
            Func::Upper,
            vec![call(Func::Trim, vec![path("input.customer.name")])],
        );
        assert!(
            lower(&p, &scope, &up, &text)
                .unwrap()
                .ends_with(".trim().to_string().to_uppercase()")
        );
        // A value that cannot be absent fills an optional field.
        let note = TypeRef {
            optional: true,
            ..text.clone()
        };
        let low = call(Func::Lower, vec![lit("A")]);
        assert!(lower(&p, &scope, &low, &note).unwrap().starts_with("Some("));
    }

    #[test]
    fn conditions_nest_and_test_presence() {
        let (p, scope) = orders_scope();
        let gt = Condition::Compare {
            left: path("input.amount"),
            op: CmpOp::Gt,
            right: lit(10),
        };
        let both = Condition::And {
            conditions: vec![
                gt.clone(),
                Condition::Not {
                    condition: Box::new(Condition::Empty {
                        value: path("input.customer.name"),
                    }),
                },
            ],
        };
        assert_eq!(
            condition_code(&p, &scope, &both).unwrap(),
            "(input.amount > 10) && (!input.customer.as_ref().map(|m| m.name.clone()).unwrap_or_default().is_empty())"
        );
        let any = Condition::In {
            value: path("input.amount"),
            values: vec![lit(1), lit(2)],
        };
        assert_eq!(
            condition_code(&p, &scope, &any).unwrap(),
            "[1, 2].contains(&input.amount)"
        );
        assert_eq!(
            condition_code(&p, &scope, &Condition::Or { conditions: vec![] }).unwrap(),
            "false"
        );
        let length = Condition::Compare {
            left: call(Func::Length, vec![path("input.customer.name")]),
            op: CmpOp::Ge,
            right: lit(3),
        };
        assert!(
            condition_code(&p, &scope, &length)
                .unwrap()
                .contains(".chars().count() as i64")
        );
    }
}
