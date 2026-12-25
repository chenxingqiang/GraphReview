# GraphReview

**See what your code changes actually affect.**

Graph-powered code review with executable evidence and self-improving review strategies.

- Understand code through dependency graphs.
- Trace changes across the entire repository.
- Verify findings with real tests.
- Improve review strategies from feedback.
- Visualize the impact of every pull request.

> Understand the impact. Verify the change. Learn from every review.

## Why GraphReview

Typical AI review starts from a Git diff. GraphReview starts from the **impact** of a change: callers, dependencies, related tests, and whether those tests still pass.

| Capability | Diff-centric review | GraphReview |
|---|---|---|
| Scope | Changed files and nearby context | Affected call chains |
| Context | Search and file reads | Structured graph queries |
| Judgment | Model reasoning | Graph analysis, review, and tests |
| Tests | Optional CI | Directed base vs head verification |
| Output | Line comments | Impact graph plus evidence |

## Quick start

```bash
cargo build --release
export PATH="$PWD/target/release:$PATH"

# In a Git repository with a feature branch checked out:
graphreview diff --base main
graphreview impact --base main
graphreview review --base main
# review / gate 发现已验证问题后，会用 gh 自动提交 GitHub issue
graphreview formal --base main
graphreview gate --repo . --base main --head HEAD
graphreview gate --repo . --diff change.diff
graphreview assess --repo .
```

`assess` 并发对照历史提交，评估变化是否可靠、价值是否足够，并给出存活预判和安全检测结果。详见 [docs/ASSESS.md](docs/ASSESS.md)。

```bash
graphreview report --open
```

`review` writes:

- `.graphreview/report.json`
- `.graphreview/report.md`
- `.graphreview/report.html`

## Demo

The pricing fixture changes `calculate_price()` from rounding to truncation. Invoice and checkout tests pass on `main` and fail on the feature branch.

```bash
./scripts/demo.sh
```

## Pipeline

1. **Diff** — changed files, lines, and symbols.
2. **Graph** — Tree-sitter index of Python and TypeScript, stored in SQLite.
3. **Impact** — direct callers, transitive callers, dependencies, related tests.
4. **Review** — concurrent shards over the impact surface. Orca orchestration is used when the Orca runtime is available; otherwise local workers review in parallel. Open Code Review remains available for the non-gate review command.
5. **Verify** — run selected tests on base and head, optionally through Anthropic `srt`.
6. **Formal** — translate changed functions into a small arithmetic IR and check equivalence plus rounding contracts. Z3 is used when the fragment is linear; otherwise the built-in checker searches for counterexamples.
7. **Evidence** — promote findings that have a base-pass / head-fail test or a formal counterexample.

## Optional integrations

```bash
npm install -g @alibaba-group/open-code-review
npm install -g @anthropic-ai/sandbox-runtime
```

SpannerCG can replace the local graph later. Phase 1 defaults to a local backend so a laptop install does not need Google Cloud Spanner.

Untrusted third-party pull requests still need a stronger isolation boundary than process-level sandboxing.

## RSI

`graphreview eval --promote` scores traversal policies and promotes a winner only after holdout replay. Gate and review then use that active policy. See [docs/DESIGN.md](docs/DESIGN.md).

## Development

```bash
cargo test
```

## License

MIT
