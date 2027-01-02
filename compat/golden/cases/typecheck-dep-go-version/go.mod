module github.com/dakimura/guff/compat/golden/cases/typecheck-dep-go-version

go 1.22

// The dependency has no `go` line, so it is compiled as go1.16 whatever this
// module says.
require example.com/dep v0.0.0

replace example.com/dep => ./dep
