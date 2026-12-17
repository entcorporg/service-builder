---
name: service-builder-patching
description: Edit a Service Builder project with `sb patch` - JSON Patch operations on pointers that select items by name or id. Use when adding, changing, moving or removing a service, route, RPC, table, consumer, job or step of a project.
metadata:
  origin: Service Builder
---

# Patching a Service Builder project

`sb patch` applies operations in order, validates the result once and saves it. If one operation fails, or the
result is not a project, nothing is written.

## When to Activate

- Any change to a project that is smaller than rewriting it
- Moving a route, table or step from one place to another
- Preparing a large change from a script

## Pointers

A path is a JSON pointer (`/services/0/routes/1`). Inside an array, a segment may be `key=value` instead of an
index: it selects the one item whose field equals the value.

```
/services/name=Orders/rpcs/name=CreateOrder/steps/id=h2
/services/name=Orders/tables/name=orders/columns/name=status
/topics/name=orders.created
```

Always use names and ids: indexes shift as soon as something is inserted. `sb describe` lists every name and
step id. Escape `/` as `~1` and `~` as `~0` inside a segment: `/routes/path=~1orders~1{id}`.

## One operation per command

```bash
sb patch replace <path> <value>
sb patch add <path> <value>             # an object key, an array index, or /- to append
sb patch insert_before <path> <value>   # next to the array item the path selects
sb patch insert_after <path> <value>
sb patch remove <path>
sb patch move <from> <path>             # e.g. a route to another service, without re-sending it
sb patch copy <from> <path>
```

A value is JSON (`6001`, `true`, `'{"kind":"literal","value":"X"}'`), `@file.json`, `-` for stdin, or plain text,
which is taken as a string (`sb patch replace /name Renamed`).

```bash
sb patch replace /services/name=Orders/port 6001
sb patch insert_after /services/name=Orders/routes/name=get_order/steps/id=h6 \
  '{"type":"log","id":"n1","level":"info","message":"reading {input.order_id}"}'
sb patch move /services/name=Orders/routes/name=get_order /services/name=Catalog/routes/-
```

## Several operations at once

Everything that must hold together (a new schema and the route that uses it) goes in one call, so the project is
never saved half-edited. Write the operations to a file with your file tool, then apply it: no shell quoting, and
the file can be reviewed.

```json
[
  { "op": "add", "path": "/messages/-", "value": { "name": "PingView", "kind": "api", "fields": [] } },
  { "op": "add", "path": "/services/name=Orders/routes/-", "value_path": "/tmp/route.json" },
  { "op": "remove", "path": "/services/name=Orders/jobs/name=heartbeat" }
]
```

```bash
sb patch /tmp/ops.json        # or: sb patch - < ops.json, or sb patch '[...]'
```

`value_path` reads the value of one operation from a JSON file.

## Reading the answer

```
saved /path/to/project.sb.json
1 error(s), 0 warning(s): code generation is blocked
new (1):
error[E_UNKNOWN_MESSAGE] /topics/0/message: ...
resolved (2):
...
3 diagnostic(s) were already there before this edit; `sb validate` lists them.
```

- `new` is what your edit broke: fix it now, in the next patch
- `WARNING: N field(s) are unknown ... and were NOT saved` means a field name is wrong: check it with `sb schema`
- A project saved with errors is still saved; it only cannot be generated

## Before writing a value

1. `sb schema <Definition>` for its exact fields (`Step`, `Route`, `Table`, `Expr`, `Condition`, `SqlCondition`)
2. Find a similar item in `sb sample showcase` and copy its shape
3. Give every new step an `id` that no other step of the project has

## Mistakes to avoid

- `add` on `/steps/id=h2` is refused (before or after?): use `insert_before` or `insert_after`
- Renaming a schema, topic or table with `replace` leaves the references behind: patch them in the same call, the
  `new` diagnostics name each one
- Re-sending a whole service to change one field: patch the field
