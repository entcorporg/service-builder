# Service Builder

Rules for any work on a Service Builder project (a `.sb.json` file and the Rust workspace generated from it).

## The CLI is the interface

- Read and edit the project with `sb`, never by opening or rewriting the `.sb.json` file directly: `sb patch` and
  `sb set` validate, migrate and report what an edit broke; a hand edit does none of it
- `sb describe` before anything else; then `sb get <pointer>` on what you need, not the whole project
- Look shapes up (`sb schema <Definition>`, `sb sample showcase`); do not guess field names

## Edits

- Select by name or id in pointers (`/services/name=Orders/steps/id=h2`), never by index
- One feature, one `sb patch` call: nothing is saved half-edited
- After every edit, read the `new` diagnostics and fix them before moving on
- `sb validate` must print 0 error before `sb save`, `sb generate` or telling the user the work is done

## Generated code

- NEVER edit the generated workspace by hand: the next `sb generate` overwrites it. Change the project
- Read generated code with `sb cat <path>` to check what a step does

## Safety

- No secret, token, key or password as a literal in the project
- `sb save` stores a version others see: do it when a set of edits is complete and valid, not after each patch
- Ask before `--discard-local`, before `sb set`, and before removing a service, table or topic
- `sb report` describes a general need only: no project names, secrets or file contents

## When something is missing

A behaviour with no step is a gap to report (`sb report "<title>" "<details>"`), not a reason to reach for a
`code` step without saying so.
