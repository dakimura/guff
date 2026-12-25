package sa2002more

import "testing"

type G[T any] struct{}

func (G[T]) m(t *testing.T) { t.FailNow() }

func (g G[T]) caller(t *testing.T) {
	go g.m(t)
	go G[T].m(g, t)
	go func() { t.FailNow() }()
}

func calls(t *testing.T) {
	go G[int]{}.m(t)
	(G[int]{}).caller(t)
	var g G[string]
	go g.m(t)
}

type L struct{ testing.TB }

func (L) FailNow() {}

func other(l L, t *testing.T, b bool) {
	go func() { l.FailNow() }()
	go func() { l.TB.FailNow() }()
	go func() {
		if b {
			t.Fatal("a")
		} else {
			t.Fatal("b")
		}
		switch {
		case b:
			t.Skip()
		default:
			t.Fatal("c")
		}
	}()
}

func (L) _(t *testing.T) { go func() { t.FailNow() }() }

func _(t *testing.T) { go func() { t.FailNow() }() }

func init() { var t *testing.T; go func() { t.FailNow() }() }

func Test1(t *testing.T) {
	for _, tt := range []struct{ f func(t *testing.T) }{
		{func(t *testing.T) { go func() { t.FailNow() }() }},
	} {
		t.Run("x", tt.f)
	}
	t.Run("y", func(t *testing.T) {
		go func(n int) {
			for {
				if n > 1 {
					t.Fatalf("%d", n)
				}
			}
		}(1)
	})
}
