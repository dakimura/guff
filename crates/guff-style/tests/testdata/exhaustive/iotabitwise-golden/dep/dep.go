// Package dep is imported by shapes: its constants' iota/bitwise answers
// travel as facts, and its enum types are filtered by its own run.
package dep

const (
	H0 = 0 + 0  // neither
	H1 = iota   // iota
	B0 = 0 + ^0 // bitwise
	B1 = 1 << 2 // bitwise
	R1 = H1     // iota, through H1
)

// D mixes members.
type D int

const (
	D0 D = iota   // iota
	D1            // iota
	D7 D = 7      // neither
	D8 D = 1 << 3 // bitwise
)

// E has no iota member: not enumerated under -i.
type E int

const (
	E1 E = 1
	E2 E = 2
)

// F is all bitwise: not enumerated under -B.
type F uint

const (
	F1 F = 1 << iota
	F2
	F3 = F1 | F2
)

// G has members only in dep_test.go: an importer does not see it as an enum.
type G int
