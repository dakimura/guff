package main

type myAtomic2 struct{}

func (myAtomic2) AddInt64(p *int64, d int64) int64 { return 0 }
func (myAtomic2) AddUintptr(p *int64, d int64) int64 { return 0 }

var atomicVar myAtomic2

func g(y int64) {
	y = atomicVar.AddInt64(&y, 1)
	y = atomicVar.AddUintptr(&y, 1)
	var o struct{ atomic myAtomic2 }
	y = o.atomic.AddInt64(&y, 1)
}
