package anchored

import "os"

// Anchored: `^fmtexcl/anchored/` matches from the start of the relative path.
func  Anchored() { // recieve
	os.Remove("x")
}

func  AnchoredNolint() {} //nolint:gofmt
