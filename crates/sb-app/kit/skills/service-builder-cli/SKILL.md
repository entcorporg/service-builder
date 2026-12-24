---
name: service-builder-cli
description: Drive Service Builder (event-driven Rust backends drawn as services, topics and steps) from the shell with the `sb` command. Use when reading, editing, validating, versioning or exporting a Service Builder project (a `.sb.json` file), or when the user mentions Service Builder, `sb`, or a project of its store.
metadata:
  origin: Service Builder
---

# Service Builder CLI

Service Builder describes a backend as one JSON project: schemas, Kafka topics, and services made of RPCs, HTTP
routes, tables, consumers and jobs, each handler being a list of typed steps. A Rust workspace is generated from
it. `sb` is the whole interface: no server to configure, every command reads the project file and every edit
writes it back, so the desktop app and you always see the same project.

## When to Activate

- The user asks to read, change, check or export a Service Builder project
- A `.sb.json` file, the generated workspace or `sb` appears in the task
- You need to know what a project contains before writing code against it

## The project a command works on

1. `-p <file>` on the command, or the `SB_PROJECT` environment variable
2. Otherwise the project loaded last: by `sb use`, or the one open in the desktop app

```bash
sb projects            # id, name, latest version, date, where it is (tab separated)
sb projects order      # only those whose id or name holds "order"
sb use orders-demo     # load it: later commands work on it, and the app window shows it
```

`sb use` refuses to overwrite changes that were not stored; store them (`sb save`) or pass `--discard-local`.
Several agents on different projects at once: give each its own `SB_PROJECT` instead of `sb use`.
Several app windows may be open, each on its own project: `sb use` moves one window only (the one that showed the
project you leave), and `-p`/`SB_PROJECT` move none.

## Workflow

```bash
sb describe                         # 1. outline: every name and step id, short enough to read whole
sb get /services/name=Orders/routes/name=get_order   # 2. only the part you will touch
sb schema Step                      # 3. the exact shape of what you are about to write
sb patch replace /services/name=Orders/port 6001     # 4. edit (see the service-builder-patching skill)
sb validate                         # 5. exit code 1 while errors block the generation
sb save                             # 6. store a version once the edits are done and valid
```

## Reading

| Command | Gives |
|---|---|
| `sb describe` | Messages, topics, and per service: RPCs, routes, tables (keys, indexes, foreign keys), consumers, jobs, fragments, with `id type` of each step |
| `sb get [pointer]` | The project JSON, or the value at a pointer. Always prefer a pointer: the whole file is large |
| `sb schema [name]` | Without a name, the definitions; with one, that definition and what it references |
| `sb sample showcase` | A valid project using every kind of step: copy structures from it (`sb sample showcase > /tmp/showcase.json`, then search the file) |
| `sb files` / `sb cat <path>` | The generated files, and the content of one. Fail while the project has errors |

## Editing

`sb patch` for targeted edits, `sb set <file>` to replace everything. Both validate the result, save it, and print
the totals plus only the diagnostics the edit introduced or fixed. Nothing is written when an edit fails.

## Output and exit codes

- The answer is on stdout; diagnostics and notes are on stderr
- `0` done, `1` the project has errors (`sb validate`), `2` the command failed (the message says why)
- A failing command names what exists (`no item has name=Order; available name: [Orders, Payments]`): read it and
  retry rather than guessing

## Exporting

```bash
sb generate ./backend     # the Cargo workspace; an empty folder or a previous export
sb infra ./backend        # docker-compose.yml, its override, Traefik, Garage
```

An infrastructure file edited by hand is not replaced: merge `<file>.sb-new` into it (adding a service needs it, or
the service is not run or routed). `--overwrite` replaces it, keeping a `<file>.sb-old`.

Only the proxy listens on every interface. The dashboard of Traefik, Adminer, Kafka UI and Mailpit are on `127.0.0.1`;
`pods.traefik.publicAdmin` opens them one by one, with `adminAuthEnv` (the variable that holds a `htpasswd -nB` line) or
`adminAllow` (addresses). Each service gets the variables of `pods.envFile` it reads, and no other: run compose with the
`--env-file` that `sb infra` prints.

A frontend of `pods.traefik.frontends` is a dev server on the host (`port`), for development only: it hands its sources to
anyone. A public one is built and served by a service of the stack, added in a compose file of your own; give its address:
`{ "name": "app", "host": "app", "upstream": "http://frontend:8080" }`.

`pods.traefik.rateAverage` and `rateBurst` limit the whole API; `rateLimits` adds a lower limit to a service, per address:
`"rateLimits": [{ "service": "Auth", "average": 20, "burst": 100 }]`.

The logs of each container are bounded: `pods.logMaxSize` (`10m`) and `logMaxFiles` (3), and for the proxy
`pods.traefik.logMaxSize` (`50m`) and `logMaxFiles` (5). A service in a compose file of your own sets its own `logging`.

The generated code is an output: change the project and generate again, never edit the export by hand.
`sb generate` also deletes, and lists, the files of an earlier export that the project no longer makes (a removed route, consumer
or service); a file without the `@generated by service-builder` header is never deleted.

## Versions

```bash
sb versions               # stored versions, newest first
sb save                   # a new version (nothing if unchanged)
sb use orders-demo --version 3   # back to an older one; it then counts as a change to store
```

## Telling the maintainers what is missing

When a step, field or check you needed does not exist, say so: `sb report "<title>" "<details>"`. The user reads the
report before anything is published: describe the general need, with no project names, secrets or file contents.
