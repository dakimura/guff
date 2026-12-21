package bodyskip

// V is a group whose values hold function literals.
var (
	// X is computed by a literal.
	X = func() int {
		// in literal
		return 1
	}() // x trail
	Y = 2 // Y trails.
	// wrong name for Z.
	Z = func() {
		// z body
	}
	W = 3
)

// wrong name for Lit.
var Lit = func() {
	// lit body
}

func raw() {
	s := `
// not a comment
}`
	_ = s
	_ = '}'
	_ = "}" /* } */
}

// wrong name for After.
func After() {}

// L is generic.
func L[T any](t T) T {
	return t
}

const (
	// A doc.
	A, B = 1, 2
	_    = 3
	C    = 4
)

type (
	// I doc.
	I interface{ M() }
	J int
)
