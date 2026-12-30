module github.com/dakimura/guff/compat/golden/cases/typecheck-dep-c-source

go 1.22

require example.com/dep v0.0.0

replace example.com/dep => ./dep
