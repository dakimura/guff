module github.com/dakimura/guff/compat/golden/cases/typecheck-dep-own-errors-line

go 1.22

// The failing package lives in a module of its own so `./...` never lints
// it: only the root that imports it can report it.
require example.com/dep v0.0.0

replace example.com/dep => ./dep
