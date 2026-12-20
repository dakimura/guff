// Package atomiccg: atomic with no TypeCheck caller in a cgo package.
package atomiccg

import "C"

type myAtomic struct{}

func (myAtomic) AddInt64(p *int64, d int64) int64 { return 0 }

var atomicVar myAtomic

func g(y int64) int64 {
	y = atomicVar.AddInt64(&y, 1)
	return y
}
