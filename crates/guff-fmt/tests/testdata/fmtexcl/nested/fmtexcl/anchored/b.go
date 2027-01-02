package anchored

import "os"

// NotAtStart: the same words further in are not at the start, so this is reported.
func  NotAtStart() { // recieve
	os.Remove("x")
}

func  NotAtStartNolint() {} //nolint:gofmt
