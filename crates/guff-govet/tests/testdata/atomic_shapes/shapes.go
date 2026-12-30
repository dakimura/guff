// Package atomicx holds every form govet atomic tells apart.
package atomicx

import (
	"sync/atomic"
	at "sync/atomic"
)

type counter struct {
	n  int64
	p  *int64
	a  [4]int64
	ps []*int64
}

type fake struct{}

func (fake) AddInt64(p *int64, d int64) int64 { return *p + d }

func shapes(x int64, p *int64, c *counter, pp **int64, m map[string]*int64, i int, u *uint32, up *uintptr, a any) {
	x = atomic.AddInt64(&x, 1)
	x = atomic.AddInt64((&x), 1)
	x = atomic.AddInt64(&(x), 1)
	(x) = atomic.AddInt64(&x, 1)
	(x) = atomic.AddInt64(&(x), 1)
	x = (atomic.AddInt64(&x, 1))
	x = (atomic.AddInt64)(&x, 1)
	x = at.AddInt64(&x, 1)
	x += atomic.AddInt64(&x, 1)
	x, y := atomic.AddInt64(&x, 1), int64(2)
	{
		x := atomic.AddInt64(&x, 1)
		_ = x
	}
	x, y = atomic.AddInt64(&x, 1), atomic.AddInt64(p, 1)
	*p = atomic.AddInt64(p, 1)
	*(p) = atomic.AddInt64(p, 1)
	*p = atomic.AddInt64((p), 1)
	(*p) = atomic.AddInt64(p, 1)
	*p = atomic.AddInt64(&*p, 1)
	**pp = atomic.AddInt64(*pp, 1)
	c.n = atomic.AddInt64(&c.n, 1)
	(*c).n = atomic.AddInt64(&c.n, 1)
	*c.p = atomic.AddInt64(c.p, 1)
	c.a[i] = atomic.AddInt64(&c.a[i], 1)
	c.a[(i)] = atomic.AddInt64(&c.a[i], 1)
	c.a[i+1] = atomic.AddInt64(&c.a[i + 1], 1)
	c.a[len(c.a)-1] = atomic.AddInt64(&c.a[len(c.a)-1], 1)
	c.a[[]int{1, 2}[0]] = atomic.AddInt64(&c.a[[]int{2, 1}[0]], 1)
	c.a[[]int{1, 2}[0]] = atomic.AddInt64(&c.a[[]int{1, 2}[0]], 1)
	c.a[1:2][0] = atomic.AddInt64(&c.a[1:2][0], 1)
	*c.ps[i] = atomic.AddInt64(c.ps[i], 1)
	*c.ps[1:][i] = atomic.AddInt64(c.ps[1:][i], 1)
	*m["a"] = atomic.AddInt64(m["a"], 1)
	*m["a"] = atomic.AddInt64(m["b"], 1)
	*a.(*int64) = atomic.AddInt64(a.(*int64), 1)
	*func() *int64 { return p }() = atomic.AddInt64(func() *int64 { return p }(), 1)
	a.(*counter).n = atomic.AddInt64(&a.(*counter).n, 1)
	*u = atomic.AddUint32(u, 1)
	*up = atomic.AddUintptr(up, 1)
	*u = atomic.OrUint32(u, 1)
	x = fake{}.AddInt64(&x, 1)
	x = atomic.LoadInt64(&x)
	add := atomic.AddInt64
	x = add(&x, 1)
	c.
		n = atomic.AddInt64(&c.n, 1)
	c.a[
		i] = atomic.AddInt64(&c.a[
		i], 1)
	_ = y
}
