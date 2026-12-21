package twins

// twin has a second implementation in twin_other.go: not reported.
func twin(a, b int) int { return a + 1 }

// lone is declared once here; the external test package's lone does not count.
func lone(a, b int) int { return a + 1 }

type Foo struct{}
type Bar struct{}
type Gen[T any] struct{ v T }

// Foo.m has a twin, Bar.m does not.
func (Foo) m(a, b int) int  { return a + 1 }
func (*Bar) m(a, b int) int { return a + 1 }

// A parenthesized pointer receiver and a generic receiver.
func (*(Foo)) n(a, b int) int { return a + 1 }
func (g *Gen[T]) k(a, b int) int { return a + 1 }

// Only a function literal and a type inside: neither is a declaration.
func outer(a, b int) int {
	type inner struct{}
	f := func(c, d int) int { return c }
	_ = inner{}
	return f(a, 1) + f(a, 2)
}

func Use() int {
	var g Gen[int]
	return twin(1, 2) + twin(3, 4) + lone(1, 2) + lone(3, 4) +
		Foo{}.m(1, 2) + Foo{}.m(3, 4) + (&Bar{}).m(1, 2) + (&Bar{}).m(3, 4) +
		(&Foo{}).n(1, 2) + (&Foo{}).n(3, 4) + g.k(1, 2) + g.k(3, 4) + outer(1, 2) + outer(3, 4)
}
