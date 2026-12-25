# GraphReview Design (Phase 1)

Understand the impact. Verify the change. Learn from every review.

Phase 1 ships Graph + Review + Verification. RSI records policies and replay scores so Phase 2 can optimize them against an independent holdout.

## Product loop

1. **Understand** — Git diff → changed symbols → call/dependency graph → impact graph.
2. **Verify** — candidate findings → selected tests → base vs head execution → formal equivalence/contracts → evidence.
3. **Evolve** — store review outcomes and score traversal / test-selection policies on replay fixtures.

## Graph backend

The default backend is local: Tree-sitter extraction, SQLite persistence, petgraph traversal.

SpannerCG is an optional adapter. When `spannercg` is not configured, GraphReview stays fully local.

Call resolution is name-based with same-file preference. That over-approximates ambiguous names, which is the safer direction for impact analysis. Compiler-accurate SCIP/LSP resolution is a later upgrade.

## Review

If `ocr` is installed and configured, GraphReview runs:

```bash
ocr review --from <base> --to <head> --format json --audience agent
```

Graph context (impact paths, related tests) is written to `.graphreview/ocr-background.md` and passed with `--background-file`.

If OCR is unavailable, a built-in reviewer still emits structured findings from the impact graph and verification results so the pipeline remains usable offline.

## Verification

Selected tests run on both base and head.

| Base | Head | Classification |
|---|---|---|
| PASS | PASS | pass |
| PASS | FAIL | candidate_regression |
| FAIL | FAIL | preexisting |
| FAIL | PASS | candidate_fix |

When `srt` is installed, commands run as `srt --settings <sandbox.json> -- <cmd>`. Otherwise GraphReview uses a restricted local runner (clean environment, timeout, no extra network tools) and labels the evidence as unsandboxed. Untrusted third-party PRs still need a stronger isolation boundary than process-level sandboxing.

## Formal verification

Changed functions are translated into a restricted IR: variables, arithmetic, `round`, and truncation.

For each modified function GraphReview checks:

- `equivalent_to_base` — base and head return the same value
- `rounded_cents` — when the base contract is cent rounding, head must equal `round(kernel, 2)`

A counterexample is a concrete input, with both outputs. That result is sound: the property does not hold.

`proved` is used only when the two IRs are identical, the body is exactly a cent-rounding expression, or Z3 returns `unsat` on a linear fragment. A search that finds no counterexample is `bounded_hold`, not a proof.

```bash
graphreview formal --base main
```

## CLI

```bash
graphreview diff --base main
graphreview impact --base main
graphreview review --base main
graphreview verify --base main
graphreview report --open
graphreview eval
```

`review` runs the full pipeline and writes `.graphreview/report.{json,md,html}`.

## RSI

Gate and review load the active traversal policy from `.graphreview/rsi/active.json`, or policy `B` when none has been promoted. Each run appends the selected tests and policy to `.graphreview/rsi/outcomes.jsonl`.

```bash
graphreview eval --expected-test test_invoice_rounding --promote
```

`--promote` scores the candidate policies, then replays the winner as a holdout. The policy is written to `active.json` only when that holdout still selects the expected test and the winner does not score below the current policy. Candidate-policy generation stays outside the scorer.
