// Package decls has declarations wsl_v5 joins, with comments inside a type.
package decls

func joined() {
	var a struct {
		// x is documented.
		x int // trailing
		/* y */ y int
	}
	var b interface {
		// M is documented.
		M() // trailing
	}
	var c int

	// The doc of a declaration stays where it is.
	var d int
	var e = func() int {
		// free
		return 1 // trailing
	}

	_, _, _, _, _ = a, b, c, d, e
}
