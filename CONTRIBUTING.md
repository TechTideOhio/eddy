# Contributing to eddy

Thank you for contributing to `eddy`, Tool 13 of The Complete TideOS Eval Kit.

## Guidelines
1. All code must compile on Rust 1.82+ stable.
2. Maintain `#![forbid(unsafe_code)]` at all times.
3. Zero warnings under `cargo clippy --all-targets -- -D warnings`.
4. Run all gates through the quiet runner: `node Tools/agent-harness/q.mjs -- cargo test`.
5. Enforce zero em-dashes and zero en-dashes across all files.
6. All CLI commands must support `--json` output formatted with `HarnessEnvelope<T>`.

## Pull Request Process
1. Fork and create a branch.
2. Add comprehensive tests for new logic.
3. Verify that `cargo fmt --check`, `cargo clippy`, and `cargo test` pass.
4. Run `eddy audit .` to verify repository governance compliance.
5. Submit the pull request against `main`.
