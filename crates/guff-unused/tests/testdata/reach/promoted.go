package promoted

type base[T any] struct{ v T }

func (b *base[T]) get() T { return b.v }
func (b *base[T]) deadGet() T { return b.v }

type outer struct{ *base[int] }

type gouter[T any] struct{ base[T] }

func (g *gouter[T]) own() T { return g.get() }

func Live() {
	o := outer{&base[int]{}}
	_ = o.get()
	g := &gouter[string]{}
	_ = g.own()
}

func dead() {
	o := outer{}
	_ = o.deadGet()
}

type deadBase[T any] struct{ v T }

func (b *deadBase[T]) get() T { return b.v }

type deadOuter struct{ deadBase[int] }

func dead2() { _ = new(deadOuter).get() }
