package copylocks

import "sync"

// The analyzer runs despite errors: an invalid recursive type must not loop.
type recursive struct{ r recursive }

func noRecursion(r recursive) {}

func noTypeParamRecursion[T1 ~[]T2, T2 ~[]T1 | string, T3 ~struct{ F T3 }](t1 T1, t2 T2, t3 T3) {}

// Invalid too: an instance is an array of itself.
type selfArray[P any] [2]selfArray[P]
type arrayA[P any] [2]arrayB[P]
type arrayB[P any] [2]arrayA[P]

func noArrayRecursion[P interface{ ~struct{ g selfArray[P] } }](a selfArray[int], b arrayA[int], c P) {}

type S struct {
	n  int
	mu sync.Mutex
}

// Not structs, or not `func()`: none of these is a lock.
type spin uint32

func (*spin) Lock()   {}
func (*spin) Unlock() {}

type tryLock struct{ n int }

func (*tryLock) Lock() error { return nil }
func (*tryLock) Unlock()     {}

func quiet(a spin, b tryLock, c struct{ s spin }) {}

func array(xs [2][3]S) {}

func terms[A S | int, B ~struct{ m sync.Mutex }, C any, D *S](a A, b B, c C, d D) {}

// `~sync.Mutex` is an error too: Mutex is not its own underlying type.
func approx[M interface {
	~sync.Mutex
	M()
}](m M) {}

func values(m map[string]S, ch chan S, x any, xs []S, dst *S) {
	xs[0] = m["k"]
	*dst = <-ch
	v, ok := x.(S)
	for _, m["k"] = range xs {
	}
	_, _ = &v, ok
}
