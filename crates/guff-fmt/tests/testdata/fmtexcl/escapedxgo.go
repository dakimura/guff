package fmtexcl

import "os"

// NotADot: an unescaped dot would match here; the escaped one does not.
func  NotADot() { // recieve
	os.Remove("x")
}

func  NotADotNolint() {} //nolint:gofmt
