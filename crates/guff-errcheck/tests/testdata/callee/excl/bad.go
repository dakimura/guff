// Package excl exercises what `exclude-functions` can and cannot name.
package excl

import "example.com/errcheckcallee/dep"

type own interface{ Close() error }

type viaStruct struct{ dep.Outer }

type viaAlias struct{ dep.Shut }

type viaPtr struct{ *viaStruct }

type gen[T any] interface{ Get(T) error }

type genImpl[T any] struct{}

func (genImpl[T]) Put(T) error { return nil }

type hooks struct{ Run func() error }

func (hooks) Stop() error { return nil }

func local() error { return nil }

func Interfaces(c dep.Closer, m dep.Middle, o dep.Outer, x dep.Other, s dep.Shut, w own) {
	c.Close()
	m.Close()
	o.Close()
	o.Sync()
	x.Close()
	s.Close()
	w.Close()
}

func Embedded(s viaStruct, a viaAlias, p viaPtr, q *viaStruct) {
	s.Close()
	s.Sync()
	a.Close()
	p.Close()
	q.Close()
	(*viaStruct).Close(q)
	dep.Outer.Close(s)
}

func Values(h hooks, g gen[int], gs gen[string], i genImpl[int], j genImpl[string]) {
	dep.Hook()
	h.Run()
	h.Stop()
	hooks.Stop(h)
	local()
	g.Get(1)
	gs.Get("")
	i.Put(1)
	j.Put("")
}

func Param[T dep.Closer](t T) {
	t.Close()
}

func Anonymous(a interface{ Close() error }, b interface{ dep.Closer }) {
	a.Close()
	b.Close()
}
