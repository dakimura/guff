package r

// static int f(void) { return 1; }
import "C"

import "example.com/dep/a"

func g() {
	C.f()
	var s string = C.f()
	a.F()
	missing()
}
