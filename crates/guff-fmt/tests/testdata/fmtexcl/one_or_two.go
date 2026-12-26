package fmtexcl

import "os"

// Alternative: the second alternative of `/(two|one)_.*`.
func  Alternative() { // recieve
	os.Remove("x")
}

func  AlternativeNolint() {} //nolint:gofmt
