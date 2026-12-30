package shapes

import (
	"context"
	"sync"
	"sync/atomic"
)

type spin uint32

func (*spin) Lock()   {}
func (*spin) Unlock() {}

type hasSpin struct{ s spin }

type errLock struct{ n int }

func (*errLock) Lock() error   { return nil }
func (*errLock) Unlock() error { return nil }

type ctxLock struct{ n int }

func (*ctxLock) Lock(context.Context) {}
func (*ctxLock) Unlock()              {}

type variadicLock struct{ n int }

func (*variadicLock) Lock(...int) {}
func (*variadicLock) Unlock()     {}

type fieldLock struct {
	Lock, Unlock func()
}

type lockOnly struct{ n int }

func (*lockOnly) Lock() {}

type valueLock struct{ n int }

func (valueLock) Lock()   {}
func (valueLock) Unlock() {}

type mixedLock struct{ n int }

func (valueLock) Other()  {}
func (mixedLock) Lock()   {}
func (*mixedLock) Unlock() {}

type plainLock struct{ n int }

func (*plainLock) Lock()   {}
func (*plainLock) Unlock() {}

type embedsValue struct{ sync.Mutex }
type embedsPtr struct{ *sync.Mutex }
type embedsLocker struct{ sync.Locker }
type embedsRW struct{ sync.RWMutex }
type embedsTwo struct {
	sync.Mutex
	sync.RWMutex
}
type shadowed struct {
	sync.Mutex
	Lock int
}
type embedsLockerAndMutex struct {
	sync.Locker
	mu sync.Mutex
}
type embedsSpin struct{ spin }

type genericLock[T any] struct{ v T }

func (*genericLock[T]) Lock()   {}
func (*genericLock[T]) Unlock() {}

type genericHolder[T any] struct{ v T }

type noCopy struct{}
type hasNoCopy struct{ _ noCopy }
type once sync.Once
type mutex sync.Mutex
type mutexAlias = sync.Mutex
type aliasHolder struct{ m mutexAlias }
type sAlias = S
type arrAlias = [2]S
type namedArr [2]S
type namedArr2 [2]namedArr
type arrField struct{ xs [2][3]S }
type arrAnon struct{ xs [2]struct{ mu sync.Mutex } }
type zeroArr struct{ _ [0]sync.Mutex }
type iface interface{ Lock(); Unlock() }

func p01(spin)                       {}
func p02(hasSpin)                    {}
func p03(errLock)                    {}
func p04(ctxLock)                    {}
func p05(variadicLock)               {}
func p06(fieldLock)                  {}
func p07(lockOnly)                   {}
func p08(valueLock)                  {}
func p09(mixedLock)                  {}
func p10(plainLock)                  {}
func p11(embedsValue)                {}
func p12(embedsPtr)                  {}
func p13(embedsLocker)               {}
func p14(embedsRW)                   {}
func p15(embedsTwo)                  {}
func p16(shadowed)                   {}
func p17(embedsLockerAndMutex)       {}
func p18(embedsSpin)                 {}
func p19(genericLock[int])           {}
func p20(genericHolder[int])         {}
func p21(genericHolder[sync.Mutex])  {}
func p22(hasNoCopy)                  {}
func p23(once)                       {}
func p24(mutex)                      {}
func p25(mutexAlias)                 {}
func p26(aliasHolder)                {}
func p27(sAlias)                     {}
func p28(arrAlias)                   {}
func p29(namedArr)                   {}
func p30(namedArr2)                  {}
func p31(arrField)                   {}
func p32(arrAnon)                    {}
func p33(zeroArr)                    {}
func p34(iface)                      {}
func p35([3]S)                       {}
func p36([2][2]S)                    {}
func p37([0]sync.Mutex)              {}
func p38([]S, map[string]S, chan S)  {}
func p39(...S)                       {}
func p40(a, b S, c int, d S)         {}
func p41(struct{ a int; b sync.Pool }) {}
func p42(atomic.Int64, atomic.Value) {}
func p43(sync.WaitGroup, sync.Map, sync.Cond, sync.Once) {}
func p44(func(S), interface{ M(S) }) {}
func p45(struct{ genericLock[int] }) {}
func p46(atomic.Pointer[int]) {}
func (s S) recv()                    {}
func (s namedArr) recv()             {}
func (genericHolder[T]) recv(T)      {}

var _ = func(s S, _ [2]S) S { return S{} }

func arrays(xs [3]S, p *[2]S, h arrField, l []spin) {
	ys := xs
	zs := *p
	w := h.xs
	q := h.xs[0]
	r := l[0]
	for _, v := range xs {
		sink(&v)
	}
	sink(&ys, &zs, &w, &q, &r)
}

// The same lock embedded twice, once through an alias: Lock is ambiguous, so
// the struct is not a lock itself.
type twice struct {
	sync.Mutex
	mutexAlias
}
type twiceDeep struct{ t [2]twice }
type once2 struct{ mutexAlias }
type ptrAlias = *sync.Mutex
type embedsPtrAlias struct{ ptrAlias }

func p47(twice)                      {}
func p48(twiceDeep)                  {}
func p49(once2)                      {}
func p50(embedsPtrAlias)             {}
func p51[T ~[16]byte | ~[2]int](T)   {}
func p52[T ~[2][2]S | ~[2]*S](T)     {}
