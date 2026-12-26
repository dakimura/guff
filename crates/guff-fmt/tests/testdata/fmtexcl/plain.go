package fmtexcl

import "os"

// Plain: no pattern matches.
func  Plain() { // recieve
	os.Remove("x")
}

func  PlainNolint() {} //nolint:gofmt
