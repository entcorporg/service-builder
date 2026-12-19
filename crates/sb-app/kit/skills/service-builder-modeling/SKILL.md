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
| `services` | `kind` `standard` (drawn by you), `mta` (ready-made mail service: its consumers carry a `mail` rule, its mails are `templates`) or `realtime` (ready-made SSE service) |

A `standard` service holds:

| Part | What it is |
|---|---|
| `rpcs` | gRPC methods, `request` and `response` being `proto` messages, called by other services (`callRpc`) |
| `routes` | HTTP endpoints for the front: `method`, `path`, `request`/`response` (`api` messages), `status` |
| `tables` | The service's own database: columns, primary key, `uniques`, `indexes`, `foreignKeys`, optional `tenantColumn` and `softDelete` |
| `consumers` | React to a topic; `idempotentOn` names the field a redelivery is recognised by |
| `jobs` | Run every `everySecs` seconds |
| `fragments` | Named step sequences shared by the handlers of the service (`include`) |

Every RPC, route, consumer, job and fragment is a list of `steps`.

## Steps

Each step has a `type` and an `id` unique in the project. The families:

| Need | Steps |
|---|---|
| Flow | `let`, `assign`, `append`, `branch`, `forEach`, `include`, `respond`, `fail`, `log` |
| Data | `sql` (select, count, aggregate, insert, update, upsert, delete on a table of the service, in the handler's transaction) |
| Events and calls | `publish`, `callRpc`, `httpCall` |
| Real time | `publishLive`, `liveGrants`, `sessionTrace`, `sessionRevoke` |
| Cache | `cacheGet`, `cacheSet`, `cacheUpdate`, `cacheDelete` |
| Protection | `rateLimit`, `verifyChallenge`, `verifyHmac`, `requirePermission`, `checkQuota`, `meter`, `flag` |
| Passwords and tokens | `hashPassword`, `verifyPassword`, `passwordStrength`, `randomToken`, `sha256`, `signJwt`, `verifyJwt`, `jwks`, `refreshRotate`, `refreshRevoke` |
| API keys | `apiKeyCreate`, `apiKeyVerify`, `apiKeyRevoke` |
| Second factor | `totpGenerate`, `totpVerify`, `recoveryCodes`, `recoveryCodeUse`, `passkeyRegisterStart`, `passkeyRegisterFinish`, `passkeyLoginStart`, `passkeyLoginFinish` |
| Secrets at rest | `encrypt`, `decrypt` |
| Files | `imageSniff`, `objectPut`, `objectGet`, `objectDelete`, `objectPresignGet`, `objectPresignPut` |
| PDF documents (invoices, quotes) | `pdfDocument` (starts one, named by `bind`), then `pdfText`, `pdfColumns`, `pdfTable`, `pdfFields`, `pdfImage`, `pdfSeparator` (each names it in `doc`), and `pdfRender` (the file in base64, for `objectPut` or the response) |
| Audit and numbering | `audit`, `auditRead`, `nextNumber` |
| Escape hatch | `code` (raw Rust, not checked by the validator) |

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
| Computed column | `computed: [{field, expr}]`, a typed `SqlExpr` (`column`, `value`, `arith`, `compare`, `and`, `or`, `not`, `isNull`, `case`, `coalesce`, `bucket`) |
| Global `count/sum/min/max` | `sql` with `op: aggregate` and `measures`, `into` a schema |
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
5. **Consumers are redelivered.** Give them `idempotentOn`, or make their writes safe to repeat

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
