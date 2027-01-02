package r

import (
	"os"

	"example.com/dep/a"
	again "example.com/dep/a"
	"example.com/dep/c"
	"example.com/dep/b"
	"example.com/dep/ok"
	"example.com/dep/none.v3"
)

// Nothing is said of what a failed import lacks, nor of what follows from it.

type embeds struct{ a.T }

type list[P a.Constraint] []P

var (
	t a.T
	_ interface{ M() } = t
	_ int              = a.F()
	_                  = map[a.T]int{t: "s"}
	_ list[int]
)

func followOn(p *a.T, e embeds) string {
	t.Missing()
	a.F(1, 2)
	a.Nothing()
	again.Nothing()
	_ = a.T{Z: 1}
	p.X = "s"
	for i, x := range a.List {
		i.foo(x)
	}
	switch y := a.Any.(type) {
	case a.T:
	}
	return a.F()
}

func nils() (*a.T, error) {
	var p *a.T = nil
	p = nil
	_ = []*a.T{p, nil}
	_ = map[string]*a.T{"": nil}
	return nil, nil
}

func infer() {
	var s string = one(a.Nothing(), 1)
	_ = one(a.Nothing(), 1) + b.F() + c.F()
}

func one[P any](p, q P) P { return p }

// The package name is guessed from the path: `none.v3`, not `none`.

func guessed() { none.F() }

// Not the failed imports' fault.

func own(e embeds) {
	e.Missing()
	missing()
	missing(); missing()
	ok.F()
	ok.Missing()
	ok.f()
	var unused int
	x, y := a.F()
	var s string = 1
}

var a = 1
