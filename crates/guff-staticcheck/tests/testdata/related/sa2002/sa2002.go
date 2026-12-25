package sa2002

import "testing"

type wrap struct{ *testing.T }

type S struct{}

func lit(t *testing.T) {
	go func() {
		t.Fatal()
	}()
}

func several(t *testing.T) {
	go func() {
		if t.Failed() {
			t.Fatal("a")
		}
		t.Skipf("b")
		t.Fatal("c")
		t.
			FailNow()
		t.Errorf("fine")
	}()
}

func named(t *testing.T) { t.Fatalf("x") }

func viaNamed(t *testing.T) {
	go named(t)
	go (named)(t)
}

func helper(t *testing.T) { named(t) }

func indirect(t *testing.T) {
	go helper(t)
}

func tb(t testing.TB) {
	go func() { t.Fatal() }()
}

func bench(b *testing.B, f *testing.F) {
	go func() { b.SkipNow() }()
	go func() { f.Skip() }()
}

func embedded(w wrap) {
	go func() { w.Fatal() }()
	go func() { w.T.Fatal() }()
}

func direct(t *testing.T) {
	go t.Fatal("x")
}

func (S) m(t *testing.T) { t.FailNow() }

func method(s S, t *testing.T) {
	go s.m(t)
	go S.m(s, t)
	f := s.m
	go f(t)
}

func (s S) inMethod(t *testing.T) {
	go func() { t.FailNow() }()
}

func variable(t *testing.T) {
	f := func() { t.FailNow() }
	go f()
	g := func() { println(); }
	g = func() { t.SkipNow() }
	go g()
}

func noCapture(t *testing.T) {
	go func(t *testing.T) { t.FailNow() }(t)
}

func deferred(t *testing.T) {
	go func() {
		defer t.FailNow()
		func() { t.FailNow() }()
		go t.FailNow()
	}()
}

func dead(t *testing.T) {
	go func() {
		return
		t.FailNow()
	}()
	go func() {
		panic(1)
		t.FailNow()
	}()
	go func() {
		t.FailNow()
		t.SkipNow()
	}()
}

func gen[T any](t *testing.T) {
	go func() { t.FailNow() }()
	go genBody[T](t)
}

func genBody[T any](t *testing.T) { t.FailNow() }

func inst(t *testing.T) { go genBody[int](t); gen[int](t) }

func expr(t *testing.T) {
	go func() { (*testing.T).FailNow(t) }()
	go func() { f := t.FailNow; f() }()
	go func() { (t).FailNow() }()
}

var pkg = func(t *testing.T) { go func() { t.FailNow() }() }

func multi(t *testing.T) {
	go func() { t.FailNow(); t.FailNow() }()
}
