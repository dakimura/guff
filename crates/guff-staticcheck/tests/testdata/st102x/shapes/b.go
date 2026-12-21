package shapes

func withLine() {
//line other.go:500
	x := 1
	_ = x
}

// returns the answer.
func Answer() int { return 42 }

// Kind is fine.
type Kind int

func (Kind) helper() {}

// the method.
func (k Kind) Method() {}

type (
	// grouped.
	Grouped int
)

// G generic, badly documented.
func Gen[T any](t T) T {
	type local struct{ u int }
	_ = local{}
	return t
}

// generic method.
func (g *Box[T]) Get() T { return g.v }

// Box holds one.
type Box[T any] struct{ v T }
