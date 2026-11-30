package extra

// SA4023 on call results (`Call`/`Extract`), the shapes the vendored
// upstream testdata does not reach.

import "example.com/sa4023/extra/dep"

type E struct{}

func (*E) Error() string { return "e" }

var global *E

// Not trivial: the nil pointer depends on b.
func maybe(b bool) error {
	var p *E
	if b {
		p = &E{}
	}
	return p
}

func pair(b bool) (int, error, error) {
	var p *E
	if b {
		p = &E{}
	}
	return 1, nil, p
}

// irutil.IsTrivial: only constants, a global, or a call of a trivial function.
func stub() error {
	var p *E
	return p
}

func loadsGlobal() error { return global }

func callsStub() error { return stub() }

func callsNonTrivial() error { return maybe(true) }

func panics() error { panic("x") }

func recA(n int) error {
	if n == 0 {
		var p *E
		return p
	}
	return recB(n - 1)
}

func recB(n int) error { return recA(n) }

type R struct{}

func (R) m(b bool) error {
	var p *E
	if b {
		p = &E{}
	}
	return p
}

func (R) mStub() error {
	var p *E
	return p
}

func generic[T any](b bool) error {
	var p *E
	if b {
		p = &E{}
	}
	return p
}

func calls(b bool, r R) {
	_ = maybe(b) == nil
	_ = maybe(b) != nil
	_ = nil == maybe(b)
	if err := maybe(b); err != nil {
		println(err)
	}

	_, e1, e2 := pair(b)
	_ = e1 == nil
	_ = e2 == nil
	if _, _, err := pair(b); err == nil {
		println()
	}

	_ = stub() == nil
	_ = loadsGlobal() == nil
	_ = callsStub() == nil
	_ = callsNonTrivial() == nil
	_ = recA(1) == nil
	_ = recB(1) == nil

	_ = r.m(b) == nil
	_ = r.mStub() == nil
	f := r.m
	_ = f(b) == nil
	g := r.mStub
	_ = g() == nil
	_ = R.m(r, b) == nil

	_ = generic[int](b) == nil
	_ = func() error { var p *E; return p }() == nil

	_ = dep.TypedNil() == nil
	_ = dep.Maybe(b) == nil
	_, de := dep.Pair(b)
	_ = de == nil
	_ = dep.Plain(b) == nil

	var err error
	if b {
		err = maybe(b)
	} else {
		err = maybe(!b)
	}
	_ = err == nil
	if b {
		err = stub()
	}
	_ = err == nil
}

// honnef's IR keeps `_ = p` as a BlankStore, which IsTrivial rejects.
func blankStore() error {
	var p *E
	_ = p
	return p
}

func blankVar() error {
	var p *E
	var _ = p
	return p
}

// The blank store is in the literal, not in blankInLit itself.
func blankInLit() error {
	var p *E
	_ = func() { _ = p }
	return p
}

func trivialLit() error {
	return func() error {
		var p *E
		return p
	}()
}

// Boxes a literal's result: trivial when the literal is.
func boxesLit() error {
	p := func() *E { return nil }()
	return p
}

func boxesBlankLit() error {
	p := func() *E {
		var q *E
		_ = q
		return q
	}()
	return p
}

// A generic instance is built from its origin's syntax: trivial too.
func genStub[T any]() error {
	var p *E
	return p
}

func callsGenStub() error { return genStub[int]() }

// Only a `var` stores to `_`; a local `const _` stores nothing.
func blankConst() error {
	const _ = 1
	var p *E
	return p
}

func pairStub() (*E, *E) { return nil, nil }

// `var _, _ = f()` stores nothing (n:1 skips blanks); `_, _ = f()` does.
func blankVarTuple() error {
	var _, _ = pairStub()
	var p *E
	return p
}

func blankAssignTuple() error {
	_, _ = pairStub()
	var p *E
	return p
}

func blanks() {
	_ = blankStore() == nil
	_ = blankVar() == nil
	_ = blankInLit() == nil
	_ = trivialLit() == nil
	_ = boxesLit() == nil
	_ = boxesBlankLit() == nil
	_ = callsGenStub() == nil
	_ = blankConst() == nil
	_ = blankVarTuple() == nil
	_ = blankAssignTuple() == nil
}

// panics never returns (a noReturn fact), so nothing after the call is
// reachable — keep it last and alone.
func callsPanics() {
	_ = panics() == nil
}
