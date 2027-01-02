package fmtexcl

import "os"

// Escaped: `escaped\.go` is a dot, not any character.
func  Escaped() { // recieve
	os.Remove("x")
}

func  EscapedNolint() {} //nolint:gofmt
