---
name: service-builder-modeling
description: How a Service Builder project is modelled - schemas, topics, services, handlers and steps - and how to turn a backend need into that model. Use when designing a new service, endpoint, event flow or table in a Service Builder project, or when choosing which step expresses a behaviour.
metadata:
  origin: Service Builder
---

# Modelling with Service Builder

The reference is the program itself: `sb schema` is derived from the model of the running build and
`sb sample showcase` is a valid project that uses every feature. This skill is the map; read those for the detail.

## When to Activate

- Designing a service, an endpoint, an event flow or a table
- Choosing between a step and another, or wondering whether a behaviour has a step
- Reviewing whether a project is modelled soundly

## The parts of a project

| Part | What it is |
|---|---|
| `messages` | Schemas, by `kind`: `event` (payload of a topic), `proto` (gRPC request/response and shared value objects), `api` (body, parameters and response of an HTTP route) |
| `topics` | A Kafka topic carries exactly one `event` message, has a `keyField` and lists its `producers` |
| `services` | `kind` `standard` (drawn by you), `mta` (ready-made mail service: its consumers carry a `mail` rule, its mails are `templates`; `mail.mailbox` = text field with the key of a user mailbox, defined at run time by `PUT /mailboxes/{key}`, with `mailboxOptional`, tried at once by `POST /mailboxes/{key}/test` `{to}` -> `{code}`; `mailFailureTopic` = topic told of its final failures, event texts `event_id`, `event_type`, `mailbox`, `code`; `mail.tags` = `[{name, value|field}]`) or `realtime` (ready-made SSE service) |

A `standard` service holds:

| Part | What it is |
|---|---|
| `rpcs` | gRPC methods, `request` and `response` being `proto` messages, called by other services (`callRpc`) |
| `routes` | HTTP endpoints for the front: `method`, `path`, `request`/`response` (`api` messages), `status` |
| `tables` | The service's own database: columns, primary key, `uniques`, `indexes`, `foreignKeys`, optional `tenantColumn` and `softDelete` |
| `consumers` | React to a topic; `idempotentOn` names the field a redelivery is recognised by. Database or network away: the event waits, without limit. Refused (`fail` 4xx, constraint): `<topic>.dlq` after 3 quick attempts. Other errors: `retry` `{attempts: 12, backoffMs: 500, maxBackoffMs: 60000}` (the defaults). `<service binary> dlq list\|show\|replay\|discard` deals with what is in the dead-letter topic |
| `jobs` | Run every `everySecs` seconds |
| `fragments` | Named step sequences shared by the handlers of the service (`include`) |

**Metrics.** Any step (but `include`) takes an optional `"metric": "hash_password"` (lower case, digits, `_`): each of its
runs is then counted in `sb_step_runs_total{service, step, outcome}` (`ok`: the flow went on; `stopped`: the step ended it,
by an error, a refusal or an answer) and timed in the histogram `sb_step_duration_seconds{service, step}`. Two steps with the
same name add up in one series. Nothing is measured until the project says where the numbers go:
`"metrics": {"exporters": ["prometheus", "otlp", "loki"]}` at its root, any of the three (`GET /metrics` on a port of the
service; OTLP/HTTP pushed to a collector; one line per run pushed to Loki). Addresses and tokens are environment variables of
the deployment, listed in the README of the export.

Nothing to model for tracing: every generated service follows a request with a W3C `traceparent` (read from the HTTP or gRPC
header or the Kafka record, sent on by `httpCall`, the calls of other services and the events of the outbox), writes its
`trace_id` on every log line of the request and on the Loki lines of the measured steps. Do not add a `traceparent` header to
an `httpCall` by hand: a header of that name replaces the one of the request.

The project itself has `fragments` too, at its root: **shared fragments**, played by the `include` steps of any service (the
token check every service repeats, a role guard). Each service gets its own copy of the steps, so a shared fragment only reads
what every handler that plays it gives (`input.token` if each of those routes has a text `token` in its request) and only
includes other shared fragments. A name is one fragment: a service cannot have a fragment named like a shared one.

Every RPC, route, consumer, job and fragment is a list of `steps`.

## Steps

Each step has a `type` and an `id` unique in the project. The families:

| Need | Steps |
|---|---|
| Flow | `let`, `assign`, `append`, `branch`, `forEach`, `include`, `respond`, `fail`, `log` |
| Data | `sql` (select, count, aggregate, insert, update, upsert, delete on a table of the service, in the handler's transaction). A select of one row that may not exist: `"foundBind": "found"` (a `bool`; the row is then the empty one) instead of the 404 or `missing` |
| Events and calls | `publish`, `callRpc`, `httpCall` (an external API; with `service`, one of the project over HTTP: `"service": "Mta", "baseUrlEnv": "MTA_HTTP_URL"` for the `/mailboxes` of a mail service) |
| Real time | `publishLive`, `liveGrants`, `sessionTrace`, `sessionRevoke` |
| Cache | `cacheGet`, `cacheSet`, `cacheUpdate`, `cacheDelete` |
| Full-text search (Meilisearch) | `searchPut`, `searchDelete` (queued in the handler's transaction, sent after the commit), `searchQuery` (typo-tolerant, `filters` on filterable fields, `sort`, `limit`, `bind` = list of the schema, `totalBind`). The index is declared on the service: `"searchIndexes": [{ "name": "products", "schema": "ProductDoc", "key": "id", "searchable": ["name"], "filterable": ["tenant_id"], "sortable": ["price"] }]`. Always filter on the tenant |
| Protection | `rateLimit`, `verifyChallenge`, `verifyHmac`, `requirePermission`, `checkQuota`, `meter`, `flag` |
| Passwords and tokens | `hashPassword`, `verifyPassword`, `passwordStrength`, `randomToken`, `sha256`, `signJwt`, `verifyJwt`, `jwks`, `refreshRotate`, `refreshRevoke` |
| API keys | `apiKeyCreate`, `apiKeyVerify`, `apiKeyRevoke` |
| Second factor | `totpGenerate`, `totpVerify`, `recoveryCodes`, `recoveryCodeUse`, `passkeyRegisterStart`, `passkeyRegisterFinish`, `passkeyLoginStart`, `passkeyLoginFinish` |
| Secrets at rest | `encrypt`, `decrypt` |
| Files | `imageSniff`, `objectPut`, `objectGet`, `objectDelete`, `objectPresignGet`, `objectPresignPut` |
| Excel workbooks | `xlsxRead` (routes only): one sheet of an `.xlsx` sent in base64 (`input`, `maxBytes` up to 5 MiB) into `bind`, a list of the API schema `schema` (single texts, numbers, booleans). `"layout": "table"`: one header line (`headerRow`), one item per line, a field takes the column named like it or `{ "field", "from": "column", "name": "Header text" }`. `"layout": "crosstab"`: `headerRows` header lines and `labelColumns` label columns, **one item per filled cell**, every field placed by `fields`: `{ "from": "label", "index": 1 }`, `{ "from": "header", "index": 2 }`, `{ "from": "value" }`, `{ "from": "cell" }` (the place, `C3`). `sheet` and the positions are expressions (a setting). Merged headers and labels are copied down; a date is read as `2027-01-04`, an hour as `05:25`. A cell that cannot be read is a `400` that names it (`allOrNothing`), or goes to `rejectedBind`, a list of `rejectedSchema` (`sheet`, `cell`, `message`), with `"mode": "partial"`. The step only opens the file: recognising what the cells mean is the flow's work |
| PDF documents (invoices, quotes) | `pdfDocument` (starts one, named by `bind`), then `pdfText`, `pdfColumns`, `pdfTable`, `pdfFields`, `pdfImage`, `pdfSeparator` (each names it in `doc`), and `pdfRender` (the file in base64, for `objectPut` or the response) |
| Audit and numbering | `audit`, `auditRead`, `nextNumber` |
| Escape hatch | `code` (raw Rust, not checked by the validator) |

Heavy steps (`hashPassword`, `verifyPassword`, `passwordStrength`, `pdfDocument`, `objectPut`, `objectGet`, `xlsxRead`) take
`maxConcurrent` (at most that many at a time in an instance, the next ones wait, a `503` after `LIMIT_WAIT_MS`, or at once when `LIMIT_MAX_WAITING` wait already) and
`concurrencyGroup` (steps of the service naming the same group share its places and ask for the same count). Put every
argon2 step of a service in one group (`"maxConcurrent": 4, "concurrencyGroup": "argon2"`): each hash takes 19 MiB.

Put slow steps (`hashPassword`, `verifyPassword`, `callRpc`, `httpCall`) before the first write of the flow. After reads
only, the connection to the database is given back while they wait; after a write, a `lock` or raw Rust, it is held with the
locked rows (`W_SLOW_STEP_AFTER_WRITE`). What was read before may have changed since: a write that depends on it checks
it again in its `where` (a single-use token: `used = false`). Read with an `sql` step, not with raw Rust, which counts as a write.

A route with `"internal": true` is for the other services only (a JWKS, a lookup between services): not routed by the
proxy, not in the OpenAPI document, not a GraphQL mutation, and a `404` for a request that came through a proxy.

To share the keys of the tokens without calls between services: on the service that signs,
`"jwksPublish": { "topic": "auth.jwks", "keyEnvs": ["JWT_SIGNING_KEY"] }` (the topic's event has `keys`, a list of a
schema with the texts `kty`, `crv`, `alg`, `kid`, `x`; the service is a producer of the topic); on a `verifyJwt` of
another service, `"source": { "kind": "topic", "topic": "auth.jwks" }`.

The list of this build is `sb schema Step`; a build may know more steps than this table.

## Values and conditions

- An `Expr` has a `kind`: `path` (`input.order_id`, a variable or a field of one), `literal`, `call` (a typed
  function such as `newUuid`), `object` (a value of a schema built field by field), `now`, a text template, or
  `raw` Rust
- A `Condition` is `compare` (`left`, `op`, `right`), `and`, `or`, or `raw`
- `input` is the request of the handler; a step that binds (`let`, `sql` with `bind`, `callRpc`...) adds a variable
  the following steps can read

Check both with `sb schema Expr` and `sb schema Condition`.

## Nested and aggregated answers

A JSON answer with objects in objects, lists per row and counters is built with typed steps, never with `code`:

| Need | How |
|---|---|
| Object per row from a joined table | `sql` select with `into`, `joins`, and `columnAs` whose names are paths: `{"suppliers.code": "supplier.code"}`. A `left` join without a match gives `null` (the field must be optional) |
| List per row from a child table | `children: [{field, table, on, columns, ...}]` on the select: one query for the whole page, not one per row |
| Counter or sum per row | `aggregates: [{field, func, table, on, expr?, filter?}]` (`count`, `sum`, `min`, `max`, `avg` over another table) |
| Keep rows by two columns or by a sum per row (`stock < alert_stock`) | `filter`: a boolean `SqlExpr` on a select (also `count`, `aggregate` over columns); in a select it may name a `computed` or `aggregates` `field`. `totalBind`, `limit`, `offset` see the kept rows. Never filter in a `forEach` |
| Computed column | `computed: [{field, expr}]`, a typed `SqlExpr` (`column`, `value`, `arith`, `compare`, `and`, `or`, `not`, `isNull`, `case`, `coalesce`, `bucket`) |
| Global `count/countDistinct/sum/min/max` | `sql` with `op: aggregate` and `measures`, `into` a schema |
| `GROUP BY` | `op: aggregate` with `groupBy`: a list (`many`) or, with `dictionary: true`, a `map<string, V>`. Per day in a time zone: a `bucket` key |
| Object in the answer | an `object` expression in `respond` or `let`; `pageCount(total, size)` for `total_pages` |
| List filled in a loop | `let` with `repeated` and `mutable` (literal `[]`), then `append` in the `forEach` |
| Free JSON, dictionary | field types `{"kind":"json"}` (a `jsonb` column, given as it is) and `{"kind":"map","value":{"kind":"int64"}}` |

The tenant and soft-delete rules of every table read (joined, child, aggregated) are applied by the generator.
A full example: `sb sample showcase`, routes `list_purchase_orders` and `get_purchase_order`. Shapes: `sb schema
Step`, `sb schema SqlExpr`. Not modeled yet: `HAVING`, a table joined to itself.

## From a need to a model

1. **Who owns the data?** One service per table owner; another service never reads its tables, it calls an RPC or
   listens to an event
2. **Synchronous or not?** The caller needs the answer now: RPC. Something happened that others may care about:
   event on a topic
3. **Schemas first.** Add the `api`/`proto`/`event` messages, then the topic, then the handler that uses them, in
   one patch
4. **Handlers as steps.** Check input (`branch` + `fail`), write (`sql`), announce (`publish`), answer (`respond`)
   A refusal undoes what the flow wrote and published, a `publish` just before the `fail` too: an event that must survive
   goes in the `fail` (`publish: {topic, payload}`), or in the `onFail` of `verifyPassword`, `totpVerify`,
   `recoveryCodeUse` and `passkeyLoginFinish`
5. **Unique values.** Put a unique index and let the insert fail: a route answers 409 (`DEJA_UTILISE`), also when the
   insert is in an RPC it calls (`callRpc`), or what
   `onConflict: [{constraint, status, code, message, params}]` of the `sql` step says. Never `count` then `insert`: two requests
   at the same time both pass the `count`. To say what blocks, `fail`, `missing` and `onConflict` take
   `params: [{field, value}]`: sent in the body, quoted by the message as `{field}` (without `params` it is a fixed text)
6. **Consumers are redelivered.** Give them `idempotentOn`, or make their writes safe to repeat

## Prefer a step to `code`

`code` and `raw` expressions are not type-checked by the validator and hide intent from the next reader. Use them
only when no step expresses the need, and report the gap: `sb report "<the missing step>" "<why>"`.

## Checklist

- [ ] Every topic has one message of kind `event` and at least one producer
- [ ] A service only touches its own tables
- [ ] Routes validate their input before writing
- [ ] Consumers are idempotent
- [ ] Secrets are never literals: they are read from the environment by the steps that need them
- [ ] `sb validate` reports 0 error
