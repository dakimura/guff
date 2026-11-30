// No rule calls TypeCheck in this package, so atomic matches by name.
package main

import (
	"sync/atomic"
	a2 "sync/atomic"
)

type myAtomic struct{}

func (myAtomic) AddInt64(p *int64, d int64) int64 { return 0 }

func (myAtomic) Add3(p *int64, d, e int64) int64 { return 0 }

var other myAtomic

type S struct{ n int64 }

func f(x *int64, y int64, s *S, p **int64) {
	y = atomic.AddInt64(&y, 1)
	y = a2.AddInt64(&y, 1)
	y = other.AddInt64(&y, 1)
	*x = atomic.AddInt64(x, 1)
	(*x) = atomic.AddInt64(x, 1)
	y = atomic.AddInt64((&y), 1)
	y = (atomic.AddInt64(&y, 1))
	s.n = atomic.AddInt64(&s.n, 1)
	var z int64
	_, z = 1, atomic.AddInt64(&z, 1)
	z, _ = atomic.AddInt64(&z, 1), 2
	_, _ = func() int { y = atomic.AddInt64(&y, 1); return 0 }(), 1
	_ = func() int { y = atomic.AddInt64(&y, 1); return 0 }()
	a, b := 1, func() int { y = atomic.AddInt64(&y, 1); return 0 }()
	_, _ = a, b
	c := func() int { y = atomic.AddInt64(&y, 1); return 0 }()
	_ = c
	d, e := func() (int, int) { y = atomic.AddInt64(&y, 1); return 0, 0 }()
	_, _ = d, e
	y = other.Add3(&y, 1, 2)
	var w int32
	w = atomic.AddInt32(&w, 1)
	y = atomic.LoadInt64(&y)
	**p = atomic.AddInt64(*p, 1)
	y += atomic.AddInt64(&y, 1)
}

func main() {}
