// The go-install wrapper is a nested module so the repository root stays
// module-free: a root go.mod changes guff's own module resolution over
// the compat fixtures (it broke the fmt gate's gofumpt-v12-diagnose
// case). Nested modules version by prefixed tags — release.yml tags
// cmd/guff/vX.Y.Z alongside every vX.Y.Z release.
module github.com/dakimura/guff/cmd/guff

go 1.23
