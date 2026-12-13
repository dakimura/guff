package p

import "time"

// The literals are in g112_forms.go; the state is per file, so these
// assignments do not suppress them.

func setEarly() {
	srv := earlyLit()
	srv.ReadTimeout = time.Second
	global2.ReadTimeout = time.Second
}

func fieldOtherFile(a *holder) { a.val.ReadTimeout = time.Second }
