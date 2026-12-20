// Package dens has comment groups of every shape.
package dens

//go:generate echo directive lines are not text
//go:noinline
func a() int { // trailing on the func line
	// next line, a separate group from the trailing one
	x := 1 // trailing
	// line after a trailing comment

	// after a blank line


	/* block
	   spanning

	   lines with a blank inside */
	return x
}

/*
 */
func b() int {
	//
	//
	return 1 /* one */ /* two */
}

//export notADoc
//extern alsoDirective
//line ignored.go:1
func c() int { return 2 }
