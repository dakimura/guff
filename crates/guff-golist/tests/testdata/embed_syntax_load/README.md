# `//go:embed` in a load without export data

`go list` resolves the patterns outside test files only with `-export` or when
an embed field is named in `-json=`. golangci-lint does neither when every
enabled linter is a `fast` one or revive, so there a pattern that matches
nothing is not an error. Test files' patterns are always resolved.

Read by `crates/guff-golist/tests/embed_load.rs` and by the golden cases
`typecheck-embed-syntaxonly*`. Nothing named `dist` or `tdist` exists, on purpose.
