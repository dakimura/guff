package fmtexcl

import "os"

// Folded: `(?i)CASE_` ignores case.
func  Folded() { // recieve
	os.Remove("x")
}

func  FoldedNolint() {} //nolint:gofmt
