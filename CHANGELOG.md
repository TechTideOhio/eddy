# Changelog

All notable changes to `eddy` will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2026-11-04

### Added
- Initial release of `eddy`, Tool 13 in The Complete TideOS Eval Kit.
- Deterministic hash-based sampling of live JSONL traffic traces with basis-point granularity (1 bp = 0.01%).
- Per-category sampling rates with inverse-probability weights (IPW) for unbiased production failure rate estimation.
- Asynchronous judge runner with bounded worker pool, subprocess command adapter, retry budgets, and timeouts.
- Append-only verdict ledger with sequential SHA-256 Merkle chain and tamper verification.
- Per-category drift detection using CUSUM (cumulative sum) charts and Wilson 95% score confidence intervals.
- Optional Rogan-Gladen (1978) judge prevalence bias correction when calibrated TPR/TNR metadata is supplied.
- Shadow deployment runner: candidate replay on live traffic, strict user_visible=false isolation, and exact McNemar paired hypothesis testing against baseline.
- Structured output formats: terminal ASCII tables, GitHub Actions Step Summary Markdown, Mermaid diagrams, and W3C OpenTelemetry spans.
- Cryptographic lockfile generation and verification (`sha256-framed-v1`).
- Soft Factory 8/8 repository hygiene auditor with zero em-dash and zero en-dash enforcement.
