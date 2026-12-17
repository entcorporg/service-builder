---
description: Change a Service Builder project (add or modify a service, route, event flow, table or step) with the sb CLI
argument-hint: <what to change>
---

# Edit a Service Builder project

**Request**: $ARGUMENTS

If the request is empty, ask what to change and stop.

## Phase 1 - Understand

```bash
sb describe
```

If it fails because no project is loaded: `sb projects`, then `sb use <id>` (ask which one when several match).
Name the services, schemas and topics the request touches. Ask when data ownership or sync versus async is unclear.

## Phase 2 - Prepare

- `sb get <pointer>` on each item to change
- `sb schema <Definition>` for each kind of value to write; copy shapes from `sb sample showcase`

## Phase 3 - Edit

One `sb patch` per coherent change; several operations go in a JSON file (`sb patch /tmp/ops.json`).
Use name and id selectors, never indexes.

## Phase 4 - Verify

- Fix every diagnostic the patch lists under `new`
- `sb validate` must print 0 error
- `sb cat <path>` on the generated handler if the behaviour should be shown

## Phase 5 - Report

Summarise what changed, the validation totals, and ask whether to store it. Run `sb save` only once the user
agrees or asked for it.
