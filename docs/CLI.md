# GraphReview CLI

```bash
graphreview diff --base main
graphreview impact --base main
graphreview review --base main
graphreview verify --base main
graphreview formal --base main
graphreview gate --repo . --base <commit> --head <commit>
graphreview gate --repo . --diff change.diff
graphreview assess --repo .
graphreview report --format markdown
graphreview report --open
graphreview eval --expected-test test_invoice_rounding
graphreview eval --expected-test test_invoice_rounding --promote
```

All commands accept `--repo <path>` and `--head <rev>`. `HEAD` is the default head.
