package walk

type getter[T any] interface{ Get(T) error }

type outerGetter[T any] interface{ getter[T] }

type getterField[T any] struct{ outerGetter[T] }

func Generic(o outerGetter[int], s outerGetter[string], f getterField[int]) {
	o.Get(1)
	s.Get("")
	f.Get(1)
}

type box[T any] struct{ val T }

func (box[T]) Put(T) error   { return nil }
func (*box[T]) Drop(T) error { return nil }

type (
	intBox      = box[int]
	intGetter   = getter[int]
	intOuter    = outerGetter[int]
	aliasOf     = intBox
	list[T any] = box[[]T]
)

type embedsAlias struct {
	intBox
	intOuter
}

func newBox() intBox { return intBox{} }

func newOuter() intOuter { return nil }

func Aliased(b intBox, p *intBox, a aliasOf, g intGetter, o intOuter, e embedsAlias, l list[int]) {
	newBox().Put(1)
	newOuter().Get(1)
	b.Put(1)
	p.Drop(1)
	a.Put(1)
	g.Get(1)
	o.Get(1)
	e.Put(1)
	e.Drop(1)
	e.Get(1)
	l.Put(nil)
}

type twoParams[K, V any] interface {
	getter[V]
	Set(K, V) error
}

type fixed interface{ getter[string] }

func Constrained[
	A getter[int],
	B outerGetter[int],
	C interface{ outerGetter[int] },
	D intGetter,
	E any,
	F getter[E],
	G twoParams[int, E],
	H fixed,
](a A, b B, c C, d D, v E, f F, g G, h H) {
	a.Get(1)
	b.Get(1)
	c.Get(1)
	d.Get(1)
	f.Get(v)
	g.Get(v)
	g.Set(1, v)
	h.Get("")
}

func Instances(t twoParams[int, string], f fixed, l interface{ outerGetter[int] }) {
	t.Get("")
	t.Set(1, "")
	f.Get("")
	l.Get(1)
	getter[int].Get(nil, 1)
	outerGetter[int].Get(nil, 1)
}

type plainOf[T any] interface{ Ping() error }

func Unsubstituted[P plainOf[int]](p P, i plainOf[string]) {
	p.Ping()
	i.Ping()
}
