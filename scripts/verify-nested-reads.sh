#!/usr/bin/env bash
# Proof, against a real PostgreSQL, that the queries generated for the nested reads of the showcase
# (`GET /tenant/purchase-orders` and `GET /tenant/purchase-orders/{id}`) give what the front end is promised:
# a nested object per row and `null` when a left join finds nothing, a list of children read in one query for the whole
# page, aggregates per row, computed fields, free JSON, a dictionary and rows per day from a `GROUP BY`; and that the
# rule of every table read (its tenant, its soft delete) holds in the joins, the children and the aggregates.
#
#   scripts/verify-nested-reads.sh            (needs docker and a built `sb`: cargo build -p sb-app --bin sb)
#
# The statements are the ones the real generator writes (`src/sql/...`), run with the parameters the flow binds, in the
# order it binds them.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
sb="${SB:-$root/target/debug/sb}"
port="${PGPORT_VERIFY:-55433}"
name="sb-nested-verify"
work="$(mktemp -d)"
trap 'docker rm -f "$name" >/dev/null 2>&1 || true; rm -rf "$work"' EXIT

"$sb" sample showcase >"$work/showcase.json"
"$sb" generate "$work/showcase.json" "$work/gen" >/dev/null

# schema.rs holds one Rust string literal per line, and each query is one `pub const NAME: &str = "...";`: json.loads
# reads both back as they are.
python3 -I - "$work/gen/services/orders/src" "$work" <<'PY'
import json, re, sys
src, out = sys.argv[1], sys.argv[2]
schema = []
for line in open(f"{src}/app/schema.rs"):
    m = re.fullmatch(r'\s*(".*"),\s*', line.rstrip("\n"))
    if m:
        schema.append(json.loads(m.group(1)))
open(f"{out}/schema.sql", "w").write("BEGIN;\n" + ";\n".join(schema) + ";\nCOMMIT;\n")
prepared = []
for file in ("sql/api/tenant/list_purchase_orders.rs", "sql/api/tenant/purchase_orders/get_purchase_order.rs"):
    for m in re.finditer(r'pub const (\w+): &str = (".*");', open(f"{src}/{file}").read()):
        prepared.append(f"PREPARE {m.group(1).lower()} AS {json.loads(m.group(2))};")
open(f"{out}/prepare.sql", "w").write("\n".join(prepared) + "\n")
PY

docker rm -f "$name" >/dev/null 2>&1 || true
docker run -d --name "$name" -e POSTGRES_PASSWORD=x -p "127.0.0.1:$port:5432" postgres:16-alpine >/dev/null
psql() { docker exec -i -e PGOPTIONS='-c client_min_messages=warning' "$name" psql -U postgres -v ON_ERROR_STOP=1 -qAt "$@"; }
for _ in $(seq 60); do docker exec "$name" pg_isready -U postgres >/dev/null 2>&1 && break; sleep 1; done
sleep 2

psql <"$work/schema.sql"
# Tenant t1: an order with a warehouse and two lines, one without a warehouse nor a line, one deleted, one whose supplier
# is deleted. Tenant t2: an order, and a line that points to an order of t1 (it must never be counted nor listed there).
psql <<'SQL'
INSERT INTO suppliers (tenant_id, supplier_id, code, name, deleted_at) VALUES
  ('t1', '00000000-0000-0000-0000-0000000000a1', 'S1', 'Acme', NULL),
  ('t1', '00000000-0000-0000-0000-0000000000a2', 'S2', 'Gone', now()),
  ('t2', '00000000-0000-0000-0000-0000000000a3', 'S3', 'Other', NULL);
INSERT INTO warehouses (tenant_id, warehouse_id, code, name) VALUES
  ('t1', '00000000-0000-0000-0000-0000000000b1', 'W1', 'Main'),
  ('t2', '00000000-0000-0000-0000-0000000000b2', 'W2', 'Theirs');
INSERT INTO purchase_orders (tenant_id, po_id, number, status, supplier_id, warehouse_id, expected_at, conditions, tags, created_at, deleted_at) VALUES
  ('t1', 1, 'PO-1', 'draft',     '00000000-0000-0000-0000-0000000000a1', '00000000-0000-0000-0000-0000000000b1', now() - interval '1 day', '{"incoterm":"FOB","days":30}', '["urgent","fragile"]', '2026-11-14T23:30:00Z', NULL),
  ('t1', 2, 'PO-2', 'confirmed', '00000000-0000-0000-0000-0000000000a1', NULL, NULL, NULL, '[]', '2026-11-14T08:00:00Z', NULL),
  ('t1', 3, 'PO-3', 'draft',     '00000000-0000-0000-0000-0000000000a1', NULL, NULL, NULL, '[]', '2026-11-14T08:00:00Z', now()),
  ('t1', 4, 'PO-4', 'draft',     '00000000-0000-0000-0000-0000000000a2', NULL, NULL, NULL, '[]', '2026-11-16T08:00:00Z', NULL),
  ('t1', 6, 'PO-6', 'received',  '00000000-0000-0000-0000-0000000000a1', '00000000-0000-0000-0000-0000000000b2', now() - interval '1 day', NULL, '{"not":"a list"}', '2026-11-16T09:00:00Z', NULL),
  ('t2', 5, 'PO-9', 'draft',     '00000000-0000-0000-0000-0000000000a3', NULL, NULL, NULL, '[]', '2026-11-14T08:00:00Z', NULL);
INSERT INTO purchase_order_lines (tenant_id, line_id, po_id, sku, ordered_qty, received_qty, unit_price) VALUES
  ('t1', '00000000-0000-0000-0000-0000000000c1', 1, 'B', 4, 1, 100),
  ('t1', '00000000-0000-0000-0000-0000000000c2', 1, 'A', 10, 10, 5),
  ('t2', '00000000-0000-0000-0000-0000000000c3', 1, 'X', 1000, 1000, 1000);
SQL

fail=0
# description, expected, statements (the prepared queries are available in each)
check() {
  local got; got="$( { cat "$work/prepare.sql"; echo "$3"; } | psql)"
  if [ "$got" = "$2" ]; then echo "ok   $1"; else echo "FAIL $1: expected [$2], got [$got]"; fail=1; fi
}
# The list, as the flow of tenant `$1` runs it (page of $2 rows, $3 skipped), kept in `r`.
list() { echo "CREATE TEMP TABLE r AS EXECUTE select_purchase_orders_n7('$1','$1','$1','received',false,'received','done','draft','not_started','in_progress','$1','$1','$1',${2:-20},${3:-0});"; }

echo "-- the list"
check "rows of the tenant, deleted ones and deleted suppliers left out, sorted" "1,2,6" \
  "$(list t1) SELECT string_agg(id::text, ',' ORDER BY number) FROM r"
check "the key is a number" "bigint" \
  "$(list t1) SELECT pg_typeof(id) FROM r LIMIT 1"
check "nested object from an inner join" "00000000-0000-0000-0000-0000000000a1|S1|Acme" \
  "$(list t1) SELECT \"supplier.id\"||'|'||\"supplier.code\"||'|'||\"supplier.name\" FROM r WHERE id = 1"
check "nested object from a left join: there, absent, and absent when the match is another tenant's" "true|false|false" \
  "$(list t1) SELECT string_agg(\"warehouse.__present\"::text, '|' ORDER BY number) FROM r"
check "the columns of a present object" "W1|Main" \
  "$(list t1) SELECT \"warehouse.code\"||'|'||\"warehouse.name\" FROM r WHERE id = 1"
check "count per row, within the tenant" "2|0|0" \
  "$(list t1) SELECT string_agg(line_count::text, '|' ORDER BY number) FROM r"
check "count per row with a filter comparing two columns" "1|0|0" \
  "$(list t1) SELECT string_agg(lines_received::text, '|' ORDER BY number) FROM r"
check "sum of a product per row, 0 without a line" "450|0|0" \
  "$(list t1) SELECT string_agg(total_amount::text, '|' ORDER BY number) FROM r"
check "computed boolean (no date: not late; received: not late)" "true|false|false" \
  "$(list t1) SELECT string_agg(is_late::text, '|' ORDER BY number) FROM r"
check "computed value picked by cases" "not_started|in_progress|done" \
  "$(list t1) SELECT string_agg(progress, '|' ORDER BY number) FROM r"
check "free JSON as it is, null when absent" "30|" \
  "$(list t1) SELECT string_agg(coalesce((conditions::jsonb->>'days'), ''), '|' ORDER BY number) FROM r WHERE id IN (1, 2)"
check "a jsonb array as a list, anything else as an empty one" "urgent,fragile||" \
  "$(list t1) SELECT string_agg(array_to_string(tags, ','), '|' ORDER BY number) FROM r"
check "the page: size and offset" "2" \
  "$(list t1 1 1) SELECT string_agg(id::text, ',') FROM r"
check "the total, whatever the page" "3" \
  "EXECUTE count_purchase_orders_n7('t1','t1','t1')"
check "another tenant sees its own rows only" "5" \
  "$(list t2) SELECT string_agg(id::text, ',') FROM r"

echo "-- the lines of the whole page, in one query"
check "children of every row, in their order, with their computed field" "1:A=50,1:B=400" \
  "CREATE TEMP TABLE c AS EXECUTE select_purchase_order_lines_n7_lines(ARRAY[1,2,6]::bigint[], 't1');
   SELECT string_agg(\"__parent\"||':'||sku||'='||line_amount, ',' ORDER BY sku) FROM c"
check "children of another tenant are not handed over" "1:X=1000000" \
  "CREATE TEMP TABLE c AS EXECUTE select_purchase_order_lines_n7_lines(ARRAY[1,2,6]::bigint[], 't2');
   SELECT string_agg(\"__parent\"||':'||sku||'='||line_amount, ',' ORDER BY sku) FROM c"

echo "-- group by"
check "a dictionary: status -> count, deleted rows left out" "confirmed=1,draft=2,received=1" \
  "CREATE TEMP TABLE d AS EXECUTE aggregate_purchase_orders_n8('t1');
   SELECT string_agg(key||'='||value, ',' ORDER BY key) FROM d"
check "rows per day, as the days are in Paris (23:30 UTC is the next day)" "2026-11-14=1,2026-11-15=1,2026-11-16=2" \
  "CREATE TEMP TABLE d AS EXECUTE aggregate_purchase_orders_n9('t1');
   SELECT string_agg(date||'='||count, ',' ORDER BY date) FROM d"

echo "-- one order"
check "the order with its nested supplier and warehouse" "PO-1|S1|true" \
  "CREATE TEMP TABLE o AS EXECUTE select_purchase_orders_d5('t1','t1',1,'t1');
   SELECT number||'|'||\"supplier.code\"||'|'||\"warehouse.__present\" FROM o"
check "an order of another tenant is not found" "0" \
  "CREATE TEMP TABLE o AS EXECUTE select_purchase_orders_d5('t2','t2',1,'t2'); SELECT count(*) FROM o"
check "its lines" "A=50,B=400" \
  "CREATE TEMP TABLE l AS EXECUTE select_purchase_order_lines_d6(1,'t1');
   SELECT string_agg(sku||'='||line_amount, ',' ORDER BY sku) FROM l"
check "measures over its lines: count, filtered count, sum, max" "2|1|14|100" \
  "CREATE TEMP TABLE s AS EXECUTE aggregate_purchase_order_lines_d7(1,'t1');
   SELECT line_count||'|'||received_count||'|'||ordered_qty||'|'||highest_price FROM s"
check "measures over no line: zeros, and a null maximum" "0|0|0|null" \
  "CREATE TEMP TABLE s AS EXECUTE aggregate_purchase_order_lines_d7(2,'t1');
   SELECT line_count||'|'||received_count||'|'||ordered_qty||'|'||coalesce(highest_price::text, 'null') FROM s"

exit $fail
