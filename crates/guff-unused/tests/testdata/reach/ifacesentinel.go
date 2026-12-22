package ifacesentinel

// A field of a `noCopy` sentinel type is used: no fields, and `Lock()` and/or
// `Unlock()` as the only methods.

type lockOnly struct{}

func (*lockOnly) Lock() {}

type lockBoth struct{}

func (*lockBoth) Lock()   {}
func (*lockBoth) Unlock() {}

type lockMore struct{}

func (*lockMore) Lock()   {}
func (*lockMore) Unlock() {}
func (*lockMore) Try()    {}

type lockArg struct{}

func (*lockArg) Lock(int) {}
func (*lockArg) Unlock()  {}

type lockEmb struct{ N }
type N struct{}

func (N) Lock() {}

type S struct {
	a lockOnly
	b lockBoth
	c lockMore
	d lockArg
	e *lockBoth
	f lockEmb
}

type base struct{ x int }

func (base) dead() {}

type mid struct{ base }
type defd mid

func Defd(d defd) int { return d.x }

type genLock[T any] struct{}

func (genLock[T]) Lock() {}

type T struct {
	g genLock[int]
	h lockAlias
	lockShadow
}

type lockAlias = lockOnly

// Embedded, a sentinel has to be kept by its methods like any other type.
type lockShadow struct{}

func (lockShadow) Lock() {}

func (T) Lock() {}
