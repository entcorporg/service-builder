//! The nested reads of the showcase (`GET /tenant/purchase-orders` and `GET /tenant/purchase-orders/{id}`): what is
//! generated for an object per row, a list of children, aggregates, a dictionary, free JSON and the page of a list.

use crate::{GeneratedFile, generate};
use sb_model::sample;

fn files() -> Vec<GeneratedFile> {
    generate(&sample::showcase()).unwrap()
}

fn text<'a>(files: &'a [GeneratedFile], path: &str) -> &'a str {
    &files
        .iter()
        .find(|f| f.path == path)
        .unwrap_or_else(|| panic!("missing {path}"))
        .content
}

/// The query `name` of a `sql/` file, as PostgreSQL receives it.
fn query(file: &str, name: &str) -> String {
    let start = format!("pub const {name}: &str = ");
    let line = file
        .lines()
        .find_map(|l| l.strip_prefix(&start))
        .unwrap_or_else(|| panic!("no query {name} in\n{file}"));
    serde_json::from_str(line.strip_suffix(';').unwrap()).unwrap()
}

const LIST_SQL: &str = "services/orders/src/sql/api/tenant/list_purchase_orders.rs";
const LIST_FLOW: &str = "services/orders/src/flows/api/tenant/list_purchase_orders.rs";
const ONE_SQL: &str = "services/orders/src/sql/api/tenant/purchase_orders/get_purchase_order.rs";
const ONE_FLOW: &str = "services/orders/src/flows/api/tenant/purchase_orders/get_purchase_order.rs";

#[test]
fn a_nested_object_is_read_from_the_columns_of_a_join() {
    let files = files();
    let select = query(text(&files, LIST_SQL), "SELECT_PURCHASE_ORDERS_N7");
    // The columns of the joined table are named after the path of the field they fill.
    for part in [
        r#"("suppliers"."supplier_id")::text AS "supplier.id""#,
        r#""suppliers"."code" AS "supplier.code""#,
        r#""warehouses"."name" AS "warehouse.name""#,
        // Whether the left join found a row is read from the key it stands on.
        r#"("warehouses"."warehouse_id" IS NOT NULL) AS "warehouse.__present""#,
    ] {
        assert!(select.contains(part), "{part}\n{select}");
    }
    // The supplier is joined for sure: no flag.
    assert!(!select.contains("supplier.__present"), "{select}");
    let flow = text(&files, LIST_FLOW);
    assert!(flow.contains("supplier: Some(pb::SupplierRef {"), "{flow}");
    assert!(
        flow.contains(r#"warehouse: if row.try_get::<bool, _>("warehouse.__present")? {"#)
            && flow.contains("Some(pb::WarehouseRef {"),
        "{flow}"
    );
}

#[test]
fn the_rule_of_every_table_holds_in_the_joins_the_children_and_the_aggregates() {
    let files = files();
    let sql = text(&files, LIST_SQL);
    let select = query(sql, "SELECT_PURCHASE_ORDERS_N7");
    for part in [
        // A joined table: its tenant and its soft delete, in the join (a left join stays one).
        r#"INNER JOIN "suppliers" ON "purchase_orders"."supplier_id" = "suppliers"."supplier_id" AND "suppliers"."tenant_id" = $1 AND "suppliers"."deleted_at" IS NULL"#,
        r#"LEFT JOIN "warehouses" ON "purchase_orders"."warehouse_id" = "warehouses"."warehouse_id" AND "warehouses"."tenant_id" = $2"#,
        r#"WHERE "purchase_orders"."tenant_id" = $3 AND "purchase_orders"."deleted_at" IS NULL"#,
        // An aggregate per row: the tenant of the table it counts.
        r#"(SELECT count(*) FROM "purchase_order_lines" WHERE "purchase_order_lines"."po_id" = "purchase_orders"."po_id" AND "purchase_order_lines"."tenant_id" = $11)"#,
    ] {
        assert!(select.contains(part), "{part}\n{select}");
    }
    // The total counts the same rows as the page.
    let count = query(sql, "COUNT_PURCHASE_ORDERS_N7");
    assert!(
        count.contains(r#""suppliers"."deleted_at" IS NULL"#)
            && count.ends_with(r#"WHERE "purchase_orders"."tenant_id" = $3 AND "purchase_orders"."deleted_at" IS NULL"#),
        "{count}"
    );
    // The children, and the rows an aggregate step groups.
    let lines = query(sql, "SELECT_PURCHASE_ORDER_LINES_N7_LINES");
    assert!(
        lines.contains(r#"= ANY($1::bigint[]) AND "purchase_order_lines"."tenant_id" = $2"#),
        "{lines}"
    );
    let by_status = query(sql, "AGGREGATE_PURCHASE_ORDERS_N8");
    assert!(
        by_status.contains(r#"WHERE "tenant_id" = $1 AND "deleted_at" IS NULL GROUP BY 1"#),
        "{by_status}"
    );
    let stats = query(text(&files, ONE_SQL), "AGGREGATE_PURCHASE_ORDER_LINES_D7");
    assert!(
        stats.ends_with(r#"WHERE "po_id" = $1 AND "tenant_id" = $2"#),
        "{stats}"
    );
    // Every tenant is bound, in the order of the query.
    let flow = text(&files, LIST_FLOW);
    let run = &flow[flow
        .find("sqlx::query(sql::SELECT_PURCHASE_ORDERS_N7)")
        .unwrap()..];
    let run = &run[..run.find(".fetch_all").unwrap()];
    assert_eq!(run.matches(".bind(").count(), 15, "{run}");
    assert_eq!(run.matches(".bind(&tenant_id)").count(), 6, "{run}");
}

#[test]
fn the_children_of_a_whole_page_are_read_in_one_query() {
    let files = files();
    let flow = text(&files, LIST_FLOW);
    // Two queries for the rows, whatever their number: the page, then the lines of all its rows. Nothing is read in the
    // loop that builds the rows.
    assert_eq!(
        flow.matches("sqlx::query(sql::SELECT_").count(),
        2,
        "{flow}"
    );
    let children = flow
        .find("sqlx::query(sql::SELECT_PURCHASE_ORDER_LINES_N7_LINES)")
        .unwrap();
    let rows = flow
        .find("let orders: Vec<pb::PurchaseOrderItem> = orders_sql_rows")
        .unwrap();
    assert!(children < rows, "{flow}");
    assert!(
        !flow[rows..].contains("SELECT_PURCHASE_ORDER_LINES"),
        "{flow}"
    );
    // An empty page reads no child at all.
    assert!(
        flow.contains("let orders_lines_rows = if orders_lines_keys.is_empty() {"),
        "{flow}"
    );
    // The rows are handed to their parent by its key.
    assert!(
        flow.contains("std::collections::HashMap<i64, Vec<pb::PurchaseOrderLine>>")
            && flow.contains("Some(key) => orders_lines.get(&key).cloned().unwrap_or_default(),"),
        "{flow}"
    );
    let sql = text(&files, LIST_SQL);
    let select = query(sql, "SELECT_PURCHASE_ORDERS_N7");
    assert!(
        select.contains(r#""purchase_orders"."po_id" AS "__key_0""#),
        "{select}"
    );
    let lines = query(sql, "SELECT_PURCHASE_ORDER_LINES_N7_LINES");
    assert!(
        lines.contains(r#""purchase_order_lines"."po_id" AS "__parent""#)
            && lines.ends_with(r#"ORDER BY "purchase_order_lines"."sku""#),
        "{lines}"
    );
}

#[test]
fn the_children_of_a_single_row_are_read_by_an_equality() {
    let mut p = sample::showcase();
    let lines = p
        .message("PurchaseOrderItem")
        .unwrap()
        .fields
        .iter()
        .find(|f| f.name == "lines")
        .unwrap()
        .clone();
    p.messages
        .iter_mut()
        .find(|m| m.name == "PurchaseOrderHead")
        .unwrap()
        .fields
        .push(lines);
    let child = p.services[0]
        .routes
        .iter()
        .flat_map(|r| &r.steps)
        .find_map(|s| match s {
            sb_model::Step::Sql { children, .. } => children.first().cloned(),
            _ => None,
        })
        .unwrap();
    let route = p.services[0]
        .routes
        .iter_mut()
        .find(|r| r.name == "get_purchase_order")
        .unwrap();
    for s in &mut route.steps {
        if let sb_model::Step::Sql { id, children, .. } = s
            && id == "d5"
        {
            *children = vec![child.clone()];
        }
    }
    let files = generate(&p).unwrap();
    // One parent row, one key: with `= ANY`, PostgreSQL plans the joins again at every execution.
    let lines = query(
        text(&files, ONE_SQL),
        "SELECT_PURCHASE_ORDER_LINES_D5_LINES",
    );
    assert!(
        lines.contains(r#"WHERE "purchase_order_lines"."po_id" = $1 AND"#),
        "{lines}"
    );
    let flow = text(&files, ONE_FLOW);
    assert!(flow.contains(".bind(order_lines_keys[0])"), "{flow}");
}

#[test]
fn aggregates_and_computed_fields_are_written_in_sql() {
    let files = files();
    let sql = text(&files, LIST_SQL);
    let select = query(sql, "SELECT_PURCHASE_ORDERS_N7");
    for part in [
        // A count with a filter that compares two columns; a sum of a product, 0 without a row.
        r#"count(*) FILTER (WHERE ("purchase_order_lines"."received_qty" >= "purchase_order_lines"."ordered_qty"))"#,
        r#"COALESCE(sum(("purchase_order_lines"."ordered_qty" * "purchase_order_lines"."unit_price")), 0)"#,
        // A boolean and a value by cases; the values of the flow are parameters, never text in the query.
        r#"(COALESCE((("purchase_orders"."expected_at" < now()) AND ("purchase_orders"."status" <> $4::text)), $5::boolean))::boolean AS "is_late""#,
        r#"CASE WHEN ("purchase_orders"."status" = $6::text) THEN $7::text WHEN ("purchase_orders"."status" = $8::text) THEN $9::text ELSE $10::text END AS "progress""#,
        // Free JSON as text; a jsonb array as a list of texts.
        r#"("purchase_orders"."conditions")::text AS "conditions""#,
        r#"ARRAY(SELECT jsonb_array_elements_text("purchase_orders"."tags"))::text[]"#,
        // A numeric key stays a number.
        r#""purchase_orders"."po_id" AS "id""#,
    ] {
        assert!(select.contains(part), "{part}\n{select}");
    }
    assert!(
        !select.contains("'received'") && !select.contains("not_started"),
        "{select}"
    );
    // A group as a dictionary, and as rows per day in a time zone.
    assert_eq!(
        query(sql, "AGGREGATE_PURCHASE_ORDERS_N8"),
        r#"SELECT COALESCE("purchase_orders"."status", '') AS "key", (count(*))::bigint AS "value" FROM "purchase_orders" WHERE "tenant_id" = $1 AND "deleted_at" IS NULL GROUP BY 1 ORDER BY 1"#
    );
    assert!(
        query(sql, "AGGREGATE_PURCHASE_ORDERS_N9").starts_with(
            r#"SELECT to_char(date_trunc('day', "purchase_orders"."created_at" AT TIME ZONE 'Europe/Paris'), 'YYYY-MM-DD') AS "date", (count(*))::bigint AS "count" FROM"#
        )
    );
    // Measures over the rows of one order: a maximum stays null without a row.
    let stats = query(text(&files, ONE_SQL), "AGGREGATE_PURCHASE_ORDER_LINES_D7");
    assert!(
        stats.contains(r#"(max("purchase_order_lines"."unit_price"))::bigint AS "highest_price""#)
            && stats.contains(r#"(COALESCE(sum("purchase_order_lines"."ordered_qty"), 0))::bigint AS "ordered_qty""#),
        "{stats}"
    );
    let flow = text(&files, LIST_FLOW);
    assert!(
        flow.contains("let by_status: std::collections::BTreeMap<String, i64> ="),
        "{flow}"
    );
}

#[test]
fn distinct_values_are_counted_in_one_read_per_row_and_over_the_rows() {
    let count_distinct: sb_model::SqlAggFunc =
        serde_json::from_value(serde_json::json!("countDistinct")).unwrap();
    let sku = || sb_model::SqlExpr::Column {
        column: "purchase_order_lines.sku".into(),
    };
    let mut p = sample::showcase();
    for r in &mut p.services[0].routes {
        for s in &mut r.steps {
            if let sb_model::Step::Sql {
                id,
                aggregates,
                measures,
                ..
            } = s
            {
                if id == "n7" {
                    aggregates[0].func = count_distinct;
                    aggregates[0].expr = Some(sku());
                }
                if id == "d7" {
                    measures[0].func = count_distinct;
                    measures[0].expr = Some(sku());
                }
            }
        }
    }
    let files = generate(&p).unwrap();
    let select = query(text(&files, LIST_SQL), "SELECT_PURCHASE_ORDERS_N7");
    assert!(
        select.contains(r#"(SELECT count(DISTINCT "purchase_order_lines"."sku") FROM "purchase_order_lines" WHERE "#),
        "{select}"
    );
    let stats = query(text(&files, ONE_SQL), "AGGREGATE_PURCHASE_ORDER_LINES_D7");
    assert!(
        stats.contains(r#"(count(DISTINCT "purchase_order_lines"."sku"))::bigint AS "#)
            && stats.ends_with(r#"WHERE "po_id" = $1 AND "tenant_id" = $2"#),
        "{stats}"
    );
}

#[test]
fn an_answer_is_composed_of_objects_and_a_list_grows_in_a_loop() {
    let files = files();
    let list = text(&files, LIST_FLOW);
    assert!(
        list.contains("page: Some(pb::PageInfo {")
            && list.contains("total_pages: eda_runtime::logic::page_count(total, size),"),
        "{list}"
    );
    let one = text(&files, ONE_FLOW);
    assert!(
        one.contains("let mut pending: Vec<pb::PendingLine> = vec![];")
            && one.contains("pending.push(pb::PendingLine {"),
        "{one}"
    );
    // No step of these two routes is Rust written by hand.
    let p = sample::showcase();
    for route in ["list_purchase_orders", "get_purchase_order"] {
        let r = p.services[0]
            .routes
            .iter()
            .find(|r| r.name == route)
            .unwrap();
        let json = serde_json::to_string(&r.steps).unwrap();
        assert!(
            !json.contains(r#""type":"code""#) && !json.contains(r#""kind":"raw""#),
            "{route}"
        );
    }
}

#[test]
fn the_contracts_say_the_shape_and_keep_free_json_as_it_is() {
    let files = files();
    let proto = files
        .iter()
        .find(|f| f.path.ends_with(".proto") && f.content.contains("message PurchaseOrderItem {"))
        .expect("the proto of the API schemas");
    for part in [
        "SupplierRef supplier = ",
        // (A message of proto3 is absent or there: `optional` is not written.)
        "WarehouseRef warehouse = ",
        "repeated PurchaseOrderLine lines = ",
        "optional string conditions = ",
        "repeated string tags = ",
        "map<string, int64> by_status = ",
        "PageInfo page = ",
    ] {
        assert!(proto.content.contains(part), "{part}\n{}", proto.content);
    }
    let build = text(&files, "contracts/build.rs");
    assert!(
        build.contains(r#".btree_map(".")"#) && build.contains("json_raw::value_opt"),
        "{build}"
    );
    assert!(text(&files, "contracts/src/lib.rs").contains("pub mod json_raw;"));
    // A project without free JSON nor dictionary has none of it.
    let plain = generate(&sample::orders()).unwrap();
    assert!(!plain.iter().any(|f| f.path == "contracts/src/json_raw.rs"));
    assert!(!text(&plain, "contracts/build.rs").contains("btree_map"));
}

#[test]
fn the_openapi_document_describes_the_nested_answer() {
    let files = files();
    let doc: serde_json::Value = serde_json::from_str(
        &files
            .iter()
            .find(|f| {
                f.path.ends_with("orders/openapi.json") || f.path.ends_with("orders.openapi.json")
            })
            .or_else(|| {
                files.iter().find(|f| {
                    f.path.ends_with("openapi.json") && f.content.contains("PurchaseOrdersPage")
                })
            })
            .expect("the OpenAPI document of the service")
            .content,
    )
    .unwrap();
    let schemas = &doc["components"]["schemas"];
    let reference =
        |name: &str| serde_json::json!({"$ref": format!("#/components/schemas/{name}")});
    let answer = &doc["paths"]["/tenant/purchase-orders"]["get"]["responses"]["200"]["content"]["application/json"]
        ["schema"];
    assert_eq!(*answer, reference("PurchaseOrdersPage"), "{answer}");
    let page = &schemas["PurchaseOrdersPage"]["properties"];
    assert_eq!(page["items"]["items"], reference("PurchaseOrderItem"));
    assert_eq!(page["page"], reference("PageInfo"));
    assert_eq!(page["by_status"]["type"], "object");
    assert!(
        page["by_status"]["additionalProperties"].is_object(),
        "{page}"
    );
    assert_eq!(page["per_day"]["items"], reference("DayCount"));
    for field in ["number", "size", "total_items", "total_pages"] {
        assert!(
            schemas["PageInfo"]["properties"][field].is_object(),
            "{field}"
        );
    }
    let item = &schemas["PurchaseOrderItem"]["properties"];
    assert_eq!(item["supplier"], reference("SupplierRef"));
    // An object that may be absent is `null`, said so.
    assert_eq!(
        item["warehouse"],
        serde_json::json!({"anyOf": [reference("WarehouseRef"), {"type": "null"}]})
    );
    assert_eq!(item["lines"]["items"], reference("PurchaseOrderLine"));
    assert_eq!(item["tags"]["items"]["type"], "string");
    // Free JSON: any value.
    assert_eq!(item["conditions"], serde_json::json!({}));
    // The key is a number of JSON.
    assert_eq!(item["id"]["type"], "integer");
    for field in ["id", "code", "name"] {
        assert_eq!(
            schemas["SupplierRef"]["properties"][field]["type"], "string",
            "{field}"
        );
    }
    let detail = &schemas["PurchaseOrderDetail"]["properties"];
    assert_eq!(detail["order"], reference("PurchaseOrderHead"));
    assert_eq!(detail["lines"]["items"], reference("PurchaseOrderLine"));
    assert_eq!(detail["stats"], reference("PurchaseOrderStats"));
    assert_eq!(detail["pending"]["items"], reference("PendingLine"));
}

#[test]
fn a_filter_compares_an_aggregate_of_the_row_with_one_of_its_columns() {
    let column = |c: &str| sb_model::SqlExpr::Column { column: c.into() };
    let mut p = sample::showcase();
    for r in &mut p.services[0].routes {
        for s in &mut r.steps {
            if let sb_model::Step::Sql {
                id,
                aggregates,
                filter,
                ..
            } = s
                && id == "n7"
            {
                *filter = Some(sb_model::SqlExpr::And {
                    all: vec![
                        sb_model::SqlExpr::Compare {
                            op: sb_model::CmpOp::Lt,
                            left: Box::new(column(&aggregates[0].field)),
                            right: Box::new(column("po_id")),
                        },
                        column("is_late"),
                    ],
                });
            }
        }
    }
    assert_eq!(sb_model::validate(&p), Vec::new());
    let files = generate(&p).unwrap();
    let sql = text(&files, LIST_SQL);
    // The count and the page keep the same rows: the subquery and the computed boolean are in both `WHERE`.
    for name in ["SELECT_PURCHASE_ORDERS_N7", "COUNT_PURCHASE_ORDERS_N7"] {
        let q = query(sql, name);
        let q = &q[q.rfind(r#" FROM "purchase_orders""#).unwrap()..];
        assert!(q.contains("((((SELECT count(*) FROM "), "{q}");
        assert!(
            q.contains(r#")::bigint < "purchase_orders"."po_id")"#),
            "{q}"
        );
        assert!(q.contains("::boolean"), "{q}");
        assert!(!q.contains("__field"), "{q}");
    }
}

/// The showcase with `lock` set on every SQL step whose operation is `op`.
fn locked(op: &str, lock: &str) -> sb_model::Project {
    fn walk(v: &mut serde_json::Value, op: &str, lock: &str) {
        match v {
            serde_json::Value::Object(o) => {
                if o.get("type").is_some_and(|t| t == "sql") && o.get("op").is_some_and(|x| x == op)
                {
                    o.insert("lock".into(), lock.into());
                }
                o.values_mut().for_each(|v| walk(v, op, lock));
            }
            serde_json::Value::Array(a) => a.iter_mut().for_each(|v| walk(v, op, lock)),
            _ => {}
        }
    }
    let mut v = serde_json::to_value(sample::showcase()).unwrap();
    walk(&mut v, op, lock);
    serde_json::from_value(v).unwrap()
}

#[test]
fn a_locked_select_locks_the_rows_of_its_own_table_until_the_commit() {
    for (lock, clause) in [("share", "FOR SHARE"), ("update", "FOR NO KEY UPDATE")] {
        let p = locked("select", lock);
        let diagnostics = sb_model::validate(&p);
        assert!(!sb_model::has_errors(&diagnostics), "{diagnostics:?}");
        let files = generate(&p).unwrap();
        // With joins, only the table of the step: a left join could not be locked at all.
        let select = query(text(&files, LIST_SQL), "SELECT_PURCHASE_ORDERS_N7");
        assert!(
            select.ends_with(&format!(r#" {clause} OF "purchase_orders""#)),
            "{select}"
        );
        // The total is a count, which cannot lock.
        let count = query(text(&files, LIST_SQL), "COUNT_PURCHASE_ORDERS_N7");
        assert!(!count.contains(" FOR "), "{count}");
    }
}

#[test]
fn only_a_select_takes_a_lock() {
    let diagnostics = sb_model::validate(&locked("update", "share"));
    assert!(
        diagnostics.iter().any(|d| d.code == "E_SQL_LOCK_OP"),
        "{diagnostics:?}"
    );
}

/// The showcase with the lines of each order held to `limit` of them.
fn limited_lines(limit: u32) -> sb_model::Project {
    let mut p = sample::showcase();
    for s in p.services[0].routes.iter_mut().flat_map(|r| &mut r.steps) {
        if let sb_model::Step::Sql { children, .. } = s {
            for child in children {
                child.limit = Some(limit);
            }
        }
    }
    p
}

#[test]
fn a_limit_on_children_holds_for_each_parent() {
    let files = generate(&limited_lines(3)).unwrap();
    let lines = query(
        text(&files, LIST_SQL),
        "SELECT_PURCHASE_ORDER_LINES_N7_LINES",
    );
    // A page: the first rows of each parent, a key asked twice read once.
    assert!(
        lines.starts_with(r#"SELECT "__children".* FROM (SELECT DISTINCT unnest($1::bigint[]) AS "key") AS "__keys" CROSS JOIN LATERAL (SELECT "#)
            && lines.contains(r#"WHERE "purchase_order_lines"."po_id" = "__keys"."key""#)
            && lines.ends_with(r#"ORDER BY "purchase_order_lines"."sku" LIMIT 3) AS "__children""#),
        "{lines}"
    );
}

#[test]
fn a_limit_on_the_children_of_a_single_row_ends_the_query() {
    let mut p = limited_lines(3);
    let child = p.services[0]
        .routes
        .iter()
        .flat_map(|r| &r.steps)
        .find_map(|s| match s {
            sb_model::Step::Sql { children, .. } => children.first().cloned(),
            _ => None,
        })
        .unwrap();
    let lines = p
        .message("PurchaseOrderItem")
        .unwrap()
        .fields
        .iter()
        .find(|f| f.name == "lines")
        .unwrap()
        .clone();
    p.messages
        .iter_mut()
        .find(|m| m.name == "PurchaseOrderHead")
        .unwrap()
        .fields
        .push(lines);
    for s in p.services[0].routes.iter_mut().flat_map(|r| &mut r.steps) {
        if let sb_model::Step::Sql { id, children, .. } = s
            && id == "d5"
        {
            *children = vec![child.clone()];
        }
    }
    let files = generate(&p).unwrap();
    let lines = query(
        text(&files, ONE_SQL),
        "SELECT_PURCHASE_ORDER_LINES_D5_LINES",
    );
    assert!(
        lines.contains(r#"WHERE "purchase_order_lines"."po_id" = $1 AND"#)
            && lines.ends_with(r#"ORDER BY "purchase_order_lines"."sku" LIMIT 3"#),
        "{lines}"
    );
}

#[test]
fn a_limit_on_children_needs_a_row_to_keep_and_an_order() {
    let codes = |p: &sb_model::Project| {
        sb_model::validate(p)
            .iter()
            .filter(|d| d.code == "E_SQL_CHILD_LIMIT")
            .count()
    };
    assert_eq!(codes(&limited_lines(3)), 0);
    assert!(codes(&limited_lines(0)) > 0);
    let mut unsorted = limited_lines(3);
    for s in unsorted.services[0]
        .routes
        .iter_mut()
        .flat_map(|r| &mut r.steps)
    {
        if let sb_model::Step::Sql { children, .. } = s {
            for child in children {
                child.order_by = None;
            }
        }
    }
    assert!(codes(&unsorted) > 0);
}

/// The list of the showcase, searched, filtered and sorted as the request asks.
fn searched() -> sb_model::Project {
    use sb_model::{
        CmpOp, Expr, Field, FieldType, Func, SqlCondition, SqlOrderFrom, SqlTest, Step,
    };
    let path = |p: &str| Expr::Path { path: p.into() };
    let text = |t: &str| Expr::Literal { value: t.into() };
    let call = |func, args| Expr::Call { func, args };
    // `draft,received`, as a query string holds a list.
    let statuses = || {
        let given = call(Func::Default, vec![path("input.statuses"), text("")]);
        call(Func::Split, vec![given, text(",")])
    };
    let mut p = sample::showcase();
    let query = p
        .messages
        .iter_mut()
        .find(|m| m.name == "PurchaseOrdersQuery")
        .unwrap();
    for (name, ty) in [
        ("q", FieldType::String),
        ("statuses", FieldType::String),
        ("warehouse", FieldType::Uuid),
        ("sort", FieldType::String),
        ("down", FieldType::Bool),
    ] {
        let mut f = Field::new(name, ty);
        f.optional = true;
        query.fields.push(f);
    }
    for s in p.services[0].routes.iter_mut().flat_map(|r| &mut r.steps) {
        if let Step::Sql {
            id,
            conditions,
            order_from,
            ..
        } = s
            && id == "n7"
        {
            let search = |column: &str, accents: bool| SqlCondition {
                test: SqlTest::Contains,
                ignore_accents: accents,
                ..SqlCondition::new(column, CmpOp::Eq, path("input.q"))
            };
            *conditions = vec![
                SqlCondition {
                    optional: true,
                    or: vec![search("number", false), search("po_id", false)],
                    ..search("suppliers.name", true)
                },
                SqlCondition {
                    optional: true,
                    test: SqlTest::In,
                    ..SqlCondition::new("status", CmpOp::Eq, statuses())
                },
                SqlCondition {
                    optional: true,
                    ..SqlCondition::new("warehouse_id", CmpOp::Eq, path("input.warehouse"))
                },
            ];
            *order_from = Some(SqlOrderFrom {
                key: path("input.sort"),
                choices: [
                    ("amount", "total_amount"),
                    ("created", "created_at"),
                    ("supplier", "suppliers.name"),
                ]
                .map(|(k, v)| (k.into(), v.into()))
                .into(),
                descending: Some(path("input.down")),
            });
        }
    }
    assert_eq!(sb_model::validate(&p), Vec::new());
    p
}

#[test]
fn an_optional_condition_keeps_every_row_when_the_request_gives_no_value() {
    let files = generate(&searched()).unwrap();
    // The page and its total keep the same rows.
    for name in ["SELECT_PURCHASE_ORDERS_N7", "COUNT_PURCHASE_ORDERS_N7"] {
        let q = query(text(&files, LIST_SQL), name);
        for part in [
            r#"WHERE ($3::text IS NULL OR replace("#,
            r#" OR "purchase_orders"."number" ILIKE $4 ESCAPE '\' OR "purchase_orders"."po_id"::text ILIKE $5 ESCAPE '\')"#,
            r#"(cardinality($6) = 0 OR "purchase_orders"."status" = ANY($6))"#,
            r#"($7::uuid IS NULL OR "purchase_orders"."warehouse_id" = $7::uuid)"#,
        ] {
            assert!(q.contains(part), "{part}\n{q}");
        }
        // Accents are dropped on both sides.
        let fold = r"regexp_replace(normalize(";
        assert_eq!(q.matches(fold).count(), 2, "{q}");
        assert!(q.contains(r"NFD), '[\u0300-\u036f]', '', 'g')"), "{q}");
    }
    let flow = text(&files, LIST_FLOW);
    assert!(
        flow.contains(".filter(|v: &String| !v.is_empty())"),
        "{flow}"
    );
}

#[test]
fn the_request_picks_the_sort_in_a_closed_list() {
    let mut p = searched();
    p.validation.language = None;
    let files = generate(&p).unwrap();
    let select = query(text(&files, LIST_SQL), "SELECT_PURCHASE_ORDERS_N7");
    assert!(select.contains(" ORDER BY {sort} LIMIT $"), "{select}");
    let flow = text(&files, LIST_FLOW);
    for part in [
        r#""" => "\"purchase_orders\".\"number\"","#,
        // A value the select computes, by its name in the row; a column, by its table: an index serves it.
        r#""amount" => "\"total_amount\"","#,
        r#""created" => "\"purchase_orders\".\"created_at\"","#,
        r#""supplier" => "\"suppliers\".\"name\"","#,
        "unknown sort, pick one of: amount, created, supplier",
        "sqlx::query(&orders_sql_text)",
    ] {
        assert!(flow.contains(part), "{part}\n{flow}");
    }
    p.validation.language = Some(sb_model::Language::Fr);
    let files = generate(&p).unwrap();
    assert!(
        text(&files, LIST_FLOW).contains("tri inconnu, choisir parmi : amount, created, supplier")
    );
}

#[test]
fn a_sort_reads_the_column_not_the_text_the_select_gives_its_name() {
    let sorted = |by: &str, then: &str, column_as: &[(&str, &str)]| {
        let mut p = sample::orders();
        sample::add_jwt(&mut p);
        sample::add_sql_reads(&mut p);
        let table = p.services[0]
            .tables
            .iter_mut()
            .find(|t| t.name == "posts")
            .unwrap();
        for (name, ty) in [
            ("ref_id", sb_model::ColumnType::Uuid),
            ("written_at", sb_model::ColumnType::Timestamp),
        ] {
            let mut column = table.columns[0].clone();
            column.name = name.into();
            column.ty = ty;
            column.primary_key = false;
            table.columns.push(column);
        }
        let route = p.services[0]
            .routes
            .iter_mut()
            .find(|r| r.name == "list_posts")
            .unwrap();
        let at = (route.steps.iter())
            .position(|s| matches!(s, sb_model::Step::Sql { .. }))
            .unwrap();
        let mut latest = route.steps[at].clone();
        if let sb_model::Step::Sql {
            id,
            bind,
            joins,
            columns,
            column_as: names,
            conditions,
            many,
            into,
            order_by,
            then_by,
            limit,
            limit_from,
            cursor,
            total_bind,
            more_bind,
            last_bind,
            ..
        } = &mut latest
        {
            *id = "latest".into();
            *bind = Some("latest".into());
            joins.clear();
            conditions.clear();
            cursor.clear();
            *many = false;
            (*into, *limit, *limit_from) = (None, None, None);
            (*total_bind, *more_bind, *last_bind) = (None, None, None);
            *columns = ["title", "ref_id", "written_at"].map(String::from).into();
            *names = column_as
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            *order_by = Some(by.into());
            then_by[0].column = then.into();
        }
        route.steps.insert(at, latest);
        let files = generate(&p).unwrap();
        let sql = (files.iter())
            .find_map(|f| f.content.split("SELECT_POSTS_LATEST: &str").nth(1))
            .expect("the select on posts");
        let sort = sql.split(" ORDER BY ").nth(1).unwrap();
        sort.split(" LIMIT").next().unwrap().replace("\\\"", "\"")
    };
    // On its own, the name is the one of the text: no index serves it, and it stops at the millisecond.
    assert_eq!(
        sorted("written_at", "ref_id", &[]),
        r#""posts"."written_at", "posts"."ref_id""#
    );
    // A column given as it is keeps its short name.
    assert_eq!(
        sorted("title", "ref_id", &[]),
        r#""title", "posts"."ref_id""#
    );
    // Another column takes the name: the sort stays on the one it names. Nothing is called `ref_id` any more.
    assert_eq!(
        sorted(
            "title",
            "ref_id",
            &[("title", "label"), ("ref_id", "title")]
        ),
        r#""posts"."title", "ref_id""#
    );
}

#[test]
fn a_cursor_gets_its_timestamp_back_whole() {
    let select = |paged: bool, shaped: bool| {
        let mut p = sample::orders();
        sample::add_jwt(&mut p);
        sample::add_sql_reads(&mut p);
        let table = p.services[0]
            .tables
            .iter_mut()
            .find(|t| t.name == "posts")
            .unwrap();
        for name in ["written_at", "read_at"] {
            let mut column = table.columns[0].clone();
            column.name = name.into();
            column.ty = sb_model::ColumnType::Timestamp;
            column.primary_key = false;
            table.columns.push(column);
        }
        let route = p.services[0]
            .routes
            .iter_mut()
            .find(|r| r.name == "list_posts")
            .unwrap();
        let step = (route.steps.iter_mut())
            .find(|s| matches!(s, sb_model::Step::Sql { .. }))
            .unwrap();
        let sb_model::Step::Sql {
            id,
            columns,
            column_as,
            computed,
            order_by,
            cursor,
            into,
            ..
        } = step
        else {
            unreachable!()
        };
        *id = "latest".into();
        columns.extend(["posts.written_at", "posts.read_at"].map(String::from));
        column_as.insert("posts.written_at".into(), "at".into());
        *order_by = Some("posts.written_at".into());
        if !paged {
            cursor.clear();
        }
        if shaped {
            for (field, column) in [("same", "posts.written_at"), ("other", "posts.read_at")] {
                computed.push(sb_model::SqlComputed {
                    field: field.into(),
                    expr: sb_model::SqlExpr::Column {
                        column: column.into(),
                    },
                });
            }
        }
        let row = into.clone().unwrap();
        let row = p.messages.iter_mut().find(|m| m.name == row).unwrap();
        let mut names = vec!["at", "read_at"];
        if shaped {
            names.extend(["same", "other"]);
        }
        for (i, name) in names.into_iter().enumerate() {
            let mut field = sb_model::Field::new(name, sb_model::FieldType::String);
            field.tag = Some(100 + i as u32);
            row.fields.push(field);
        }
        let files = generate(&p).unwrap();
        let sql = (files.iter())
            .find_map(|f| f.content.split("SELECT_POSTS_LATEST: &str").nth(1))
            .expect("the select on posts");
        sql.split(" FROM ").next().unwrap().replace("\\\"", "\"")
    };
    let text = |column: &str, precision: &str, alias: &str| {
        format!(
            r#"to_char("posts"."{column}" AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.{precision}"Z"') AS "{alias}""#
        )
    };
    for shaped in [false, true] {
        // The key of the cursor comes back as the column holds it: cut to the millisecond, it would skip or repeat the
        // rows of that millisecond. The other dates, and the selects without a cursor, are written as ever.
        let sql = select(true, shaped);
        assert!(sql.contains(&text("written_at", "US", "at")), "{sql}");
        assert!(sql.contains(&text("read_at", "MS", "read_at")), "{sql}");
        if shaped {
            assert!(sql.contains(&text("written_at", "US", "same")), "{sql}");
            assert!(sql.contains(&text("read_at", "MS", "other")), "{sql}");
        }
        let sql = select(false, shaped);
        assert!(sql.contains(&text("written_at", "MS", "at")), "{sql}");
        assert!(!sql.contains(".US"), "{sql}");
    }
}

#[test]
fn a_select_sorts_on_a_field_it_computes() {
    let mut p = sample::showcase();
    for s in p.services[0].routes.iter_mut().flat_map(|r| &mut r.steps) {
        if let sb_model::Step::Sql {
            id,
            order_by,
            then_by,
            ..
        } = s
            && id == "n7"
        {
            *order_by = Some("progress".into());
            *then_by = vec![sb_model::SqlSort {
                column: "line_count".into(),
                descending: true,
            }];
        }
    }
    assert_eq!(sb_model::validate(&p), Vec::new());
    let files = generate(&p).unwrap();
    let select = query(text(&files, LIST_SQL), "SELECT_PURCHASE_ORDERS_N7");
    assert!(
        select.contains(r#" ORDER BY "progress", "line_count" DESC LIMIT "#),
        "{select}"
    );
}
