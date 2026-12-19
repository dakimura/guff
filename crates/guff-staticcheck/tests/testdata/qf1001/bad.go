package pkg

func fn() {
	var a, b, c bool
	var e, f, g int
	var h, i float64

	_ = !(a && b && (!c || e > f) && g == f)
	_ = !(a && (b || c))
	_ = !(a && h > i)

	// Fix lists of other lengths: only the plain form (nothing to recurse
	// into), and the recursive form with nothing left to simplify.
	_ = !(a && b)
	_ = !((a && b) || c)
}
