package generic

import "example.com/qf1008/dep"

// A method selected through a generic embedded type is a copy per selection
// path; upstream compares it with what the shorter selector finds.

type getter[T any] interface{ Get(T) error }

type Fixed interface{ getter[string] }

type Plain interface{ Close() error }

type viaFixed struct{ Fixed }

type viaPlain struct{ Plain }

func fixed(s viaFixed, p viaPlain) {
	_ = s.Fixed.Get("")
	_ = p.Plain.Close()
}

type base[T any] struct{ F T }

func (b base[T]) Val() T   { return b.F }
func (b *base[T]) Ptr() *T { return &b.F }

type viaInst struct{ base[int] }

type viaPtr struct{ *base[int] }

type viaParam[T any] struct{ base[T] }

type intBase = base[int]

type viaAlias struct{ intBase }

func structs(a viaInst, b viaPtr, c viaParam[string], d viaAlias) {
	_ = a.base.Val()
	_ = a.base.Ptr()
	_ = a.base.F
	_ = b.base.Val()
	_ = b.base.Ptr()
	_ = c.base.Val()
	_ = c.base.F
	_ = d.intBase.Val()
	_ = d.intBase.F
	f := a.base.Val
	_ = f
}

func inGeneric[T any](c viaParam[T], g viaGetter[T], v T) {
	_ = c.base.Val()
	_ = c.base.F
	_ = g.getter.Get(v)
}

type viaGetter[T any] struct{ getter[T] }

type viaGetterInt struct{ getter[int] }

func ifaces(g viaGetter[int], h viaGetterInt) {
	_ = g.getter.Get(1)
	_ = h.getter.Get(1)
}

type outer[T any] interface{ getter[T] }

type viaOuter struct{ outer[int] }

type viaDep struct {
	dep.Source[string]
	*dep.Base[int]
}

type viaDepFixed struct{ dep.StrSource }

func deps(o viaOuter, d viaDep, e viaDepFixed) {
	_ = o.outer.Get(1)
	_ = d.Source.Read()
	_ = d.Base.Do()
	_ = d.Base.V
	_ = e.StrSource.Read()
}

// Two levels: both names can go.
type mid struct{ viaInst }

func levels(m mid) {
	_ = m.viaInst.base.Val()
	_ = m.viaInst.Val()
	_ = m.base.Val()
}

// Shadowed or ambiguous without the embedded name: kept.
type shadow struct{ base[int] }

func (shadow) Val() int { return 0 }

type other[T any] struct{}

func (other[T]) Val() (t T) { return t }

type ambiguous struct {
	base[int]
	other[int]
}

type sameOrigin struct {
	viaInst
	base[string]
}

func kept(s shadow, a ambiguous, o sameOrigin) {
	_ = s.base.Val()
	_ = a.base.Val()
	_ = a.other.Val()
	_ = o.viaInst.Val()
	_ = o.base.Val()
}

type plainOuter struct{ dep.Plain }

// A chain that starts at a package name: only the part after the variable can
// be shortened.
func qualified() {
	_ = dep.V.Base.Do()
	_ = dep.V.Base.V
	_ = dep.P.Plain.F
	_ = (dep.P).Plain.F
	_ = dep.P.Plain.Deep.G
	dep.P.Plain.F = 1
	_ = dep.New().Plain.F
	_ = dep.P.F
	_ = dep.P.Named.F
	_ = dep.Plain.Get(plainOuter{}.Plain)
}
