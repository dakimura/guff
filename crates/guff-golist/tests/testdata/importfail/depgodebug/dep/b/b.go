package b

import "example.com/dep/a"

// H calls a.
func H() { a.F() }
