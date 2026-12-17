---
description: Review the current Service Builder project (validation, modelling, reliability, security) without changing it
argument-hint: [service name | blank for the whole project]
---

# Review a Service Builder project

**Scope**: $ARGUMENTS (blank: the whole project)

Read-only: do not run `sb patch`, `sb set` or `sb save`.

1. `sb validate` - keep the totals and the errors
2. `sb describe` - limit the review to the service named in the scope, if any
3. `sb get <pointer>` on every handler that writes, publishes, authenticates or calls out
4. Check, in this order:
   - **Security**: routes without authentication, webhooks without `verifyHmac`, secrets as literals, public routes
     without `rateLimit`, tenant tables read without the tenant
   - **Reliability**: consumers without `idempotentOn`, events published before the write, missing events
   - **Modelling**: a service reaching into another's data, `code` steps where a typed step exists, queries with no
     `limit`, missing constraints and indexes
5. Report each finding as:

```
[CRITICAL|HIGH|MEDIUM] <title>
Where: <pointer>
Why: <the concrete failure>
Fix: <the patch, in one line>
```

End with **Ready** or **Fix first**, and the validator's totals. Use the `service-builder-reviewer` agent when it
is available.
