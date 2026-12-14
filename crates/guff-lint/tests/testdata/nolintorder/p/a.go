// Package p holds unused //nolint directives whose nolintlint findings all
// share one text, so `max-same-issues: 3` decides which of them are printed.
// Upstream keeps the first three nolintlint produced: files in
// CompiledGoFiles order (non-test by name, then _test.go by name), each
// file's comments in source order.
package p

func aOne() int { return 1 } //nolint:errcheck
