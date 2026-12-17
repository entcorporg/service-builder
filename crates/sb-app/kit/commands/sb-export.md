---
description: Validate the current Service Builder project and write its generated Rust workspace (and optionally the container files)
argument-hint: <directory> [--infra]
---

# Export a Service Builder project

**Input**: $ARGUMENTS

If no directory is given, ask for one and stop. The directory must be empty or hold a previous export: `sb`
refuses a folder whose `Cargo.toml` it did not generate.

1. `sb validate` - stop and list the errors if the exit code is 1; offer to fix them
2. `sb generate <directory>`
3. If `--infra` was given: `sb infra <directory>`, and show the start commands it prints
4. `cargo check` in the directory when a Rust toolchain is available, and report its result
5. Report the number of files written and where

Never edit the exported files: the next export overwrites them. A change belongs in the project (`/sb-edit`).
