package shapes

import (
	"cmp"
	"fmt"
	"sync"
)

type lockSet interface{ sync.Mutex | sync.RWMutex }
type mixSet interface{ int | S | sync.Mutex }
type tildeSet interface {
	~struct{ mu sync.Mutex } | ~int
}
type nestedSet interface{ lockSet | string }
type narrowed interface {
	mixSet
	S | string
}
type withMethod interface {
	S | plainLock
	Lock()
}
type ptrSet interface{ *sync.Mutex | *S }
type comparableSet interface {
	comparable
	S | int
}
type emptySet interface {
	int
	string
}

func t01[T sync.Mutex](T)                    {}
func t02[T ~struct{ mu sync.Mutex }](T)      {}
func t03[T lockSet](T)                       {}
func t04[T mixSet](T)                        {}
func t05[T tildeSet](T)                      {}
func t06[T nestedSet](T)                     {}
func t07[T narrowed](T)                      {}
func t08[T withMethod](T)                    {}
func t09[T ptrSet](T)                        {}
func t10[T comparableSet](T)                 {}
func t11[T emptySet](T)                      {}
func t12[T any](T)                           {}
func t13[T comparable](T)                    {}
func t14[T cmp.Ordered](T)                   {}
func t15[T sync.Locker](T)                   {}
func t16[T [2]S](T)                          {}
func t17[T ~[2]S | ~[3]sync.Mutex](T)        {}
func t18[T S](struct{ v T })                 {}
func t19[T S](genericHolder[T])              {}
func t20[T S]([2]T)                          {}
func t21[T S]([]T, *T, ...T)                 {}
func t22[T fmt.Stringer](T)                  {}
func t23[T ~*struct{ mu sync.Mutex }](T)     {}
func t24[A ~[]B, B ~[]A | string](A, B)      {}
func t25[A S, B int | string](A, B)          {}
func t26[P interface{ *V; Lock() }, V S](P, V) {}
func t27[T interface{ S }](T)                {}
func t28[T interface{ ~struct{ n int; mu sync.Mutex } }](T) {}
func t29[T struct{ s S } | struct{ q sync.Mutex }](T) {}

func body[M sync.Mutex, N mixSet](p *M, xs []M, m map[string]N, ch chan N) (M, N) {
	x := *p
	*p = xs[0]
	v, ok := m["k"]
	w := <-ch
	for _, e := range xs {
		sink(&e)
	}
	for i := *p; ; {
		sink(&i)
		break
	}
	sink(x, v, ok, w)
	return *p, w
}

func (g *genericHolder[T]) get() T { return g.v }
func forInit(p *S) {
	for s, i := *p, 0; i < 1; i++ {
		sink(&s)
	}
	for s, i := (S{}), 0; i < 1; i++ {
		sink(&s)
	}
	for a, i := ([2]S{}), 0; i < 1; i++ {
		sink(&a)
	}
	for v, ok := any(p).(S); ok; {
		sink(&v)
	}
}
