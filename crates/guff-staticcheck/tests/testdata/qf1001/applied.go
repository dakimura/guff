package pkg

func id(x bool) bool { return x }

func fn() {
	var a, b bool
	var e, f, g int

	// A single fix each, so `--fix` applies them: go/printer's spacing, not
	// the source's.
	_ = !(e+f > g && a)
	_ = !(e + f > g*2 || id(a))
	_ = id(!(e+f > g && a))
	if !(a && e*f == g) {
	}
	_ = !(a && b)
}
