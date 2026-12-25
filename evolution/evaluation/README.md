# Policy evaluation

`graphreview eval` replays the current repository against the default traversal policies and scores:

- whether the expected test is selected
- how many tests and functions were pulled in

The scorer stays independent from policy generation. A candidate policy is not promoted from training fixtures alone.

`graphreview eval --promote` writes `.graphreview/rsi/promotion.json`. It updates `.graphreview/rsi/active.json` only when the holdout replay still selects the expected test. Gate and review read that active policy on the next run.
