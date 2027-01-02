package fmtexcl

import "os"

// NotFolded: `UPPERCASE` does not.
func  NotFolded() { // recieve
	os.Remove("x")
}

func  NotFoldedNolint() {} //nolint:gofmt
