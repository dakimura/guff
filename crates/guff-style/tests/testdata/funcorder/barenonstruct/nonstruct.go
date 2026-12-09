package barenonstruct

// Bare `New`/`Must` whose result is not a struct of this package: nothing to
// order against.

func New() int {
	return 0
}

func Must() []Foo {
	return nil
}

type Foo struct{}

type Bar struct{}

// After the struct: fine.
func NewBar() Bar {
	return Bar{}
}
