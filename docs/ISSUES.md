# 自动提交 Issue

`graphreview review` 和 `graphreview gate` 在写出本地报告后，会用 `gh` 把问题提交到当前仓库的 GitHub remote。

- 只处理已验证发现，或严重级别不是 `low` 的审查意见。
- 合并建议为 `通过` 时，gate 不创建 issue。
- 同一指纹的未关闭 issue 已存在时跳过，避免重复提交。
- 没有 GitHub remote，或本机没有 `gh` 时，审查本身仍成功，结果写在 `.graphreview/issues.json`。

需要本机已登录 `gh`，并且 `origin` 指向 GitHub。
