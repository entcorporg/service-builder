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
| Flow | `let`, `assign`, `branch`, `forEach`, `include`, `respond`, `fail`, `log` |
| Data | `sql` (select, insert, update, delete on a table of the service, in the handler's transaction) |
| Events and calls | `publish`, `callRpc`, `httpCall` |
| Real time | `publishLive`, `liveGrants`, `sessionTrace`, `sessionRevoke` |
| Cache | `cacheGet`, `cacheSet`, `cacheUpdate`, `cacheDelete` |
| Protection | `rateLimit`, `verifyChallenge`, `verifyHmac`, `requirePermission`, `checkQuota`, `meter`, `flag` |
| Passwords and tokens | `hashPassword`, `verifyPassword`, `passwordStrength`, `randomToken`, `sha256`, `signJwt`, `verifyJwt`, `jwks`, `refreshRotate`, `refreshRevoke` |
| API keys | `apiKeyCreate`, `apiKeyVerify`, `apiKeyRevoke` |
| Second factor | `totpGenerate`, `totpVerify`, `recoveryCodes`, `recoveryCodeUse`, `passkeyRegisterStart`, `passkeyRegisterFinish`, `passkeyLoginStart`, `passkeyLoginFinish` |
| Secrets at rest | `encrypt`, `decrypt` |
| Files | `imageSniff`, `objectPut`, `objectGet`, `objectDelete`, `objectPresignGet`, `objectPresignPut` |
| Audit and numbering | `audit`, `auditRead`, `nextNumber` |
| Escape hatch | `code` (raw Rust, not checked by the validator) |

The list of this build is `sb schema Step`; a build may know more steps than this table.

## Values and conditions

- An `Expr` has a `kind`: `path` (`input.order_id`, a variable or a field of one), `literal`, `call` (a typed
  function such as `newUuid`), `now`, a text template, or `raw` Rust
- A `Condition` is `compare` (`left`, `op`, `right`), `and`, `or`, or `raw`
- `input` is the request of the handler; a step that binds (`let`, `sql` with `bind`, `callRpc`...) adds a variable
  the following steps can read

Check both with `sb schema Expr` and `sb schema Condition`.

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
