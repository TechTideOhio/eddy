# Agent Guidelines for eddy

Follow the canonical workspace instructions in `AGENTS.md` at workspace root.

## Specific Crate Directives
- Pure Rust, zero unsafe code (`#![forbid(unsafe_code)]`).
- All subcommands support `--json` and output `HarnessEnvelope<T>`.
- Strict typography: zero em-dashes and zero en-dashes across all files.
- Single static binary under 2.0 MB with zero -sys FFI dependencies.
- Verify with quiet runner: `node Tools/agent-harness/q.mjs -- <command>`.
