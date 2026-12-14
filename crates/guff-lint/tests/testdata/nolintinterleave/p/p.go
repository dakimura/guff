// Package p holds directives whose nolintlint findings share a line, so the
// default uniq-by-line keeps whichever upstream emitted first. Per directive
// upstream appends: leading space, malformed, not-specific, the unused
// candidates (one per linter), no-explanation.
package p

import "os"

// Unused, no explanation: upstream emits unused before explanation.
func one() int {
	//nolint:errcheck
	return 1
}

// Two linters, both unused, no explanation.
func two() int {
	//nolint:errcheck,govet
	return 2
}

// Bare directive: not-specific, unused, explanation.
func three() int {
	//nolint
	return 3
}

// Used: only the explanation is left.
func four() {
	os.Remove("x") //nolint:errcheck
}

// Leading space: leading-space first.
func five() int {
	// nolint:errcheck
	return 5
}

// Explained and unused: only unused.
func six() int {
	//nolint:errcheck // not needed
	return 6
}

// Allowed without explanation: only unused.
func seven() int {
	//nolint:govet
	return 7
}
