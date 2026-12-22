// Package funcs calls function values through selectors.
//
// kisielk's `selectorAndFunc` wants the selector to resolve to a *types.Func.
// A field or variable of function type does not, so such a call has neither a
// SelectorName nor a FuncName, and golangci prints no name.
package funcs

import (
	"io"
	"iter"
	"os"

	"example.com/errcheckcallee/dep"
)

type fn func() error

type inner struct{ run func() error }

type holder struct {
	f     func(int) error
	named fn
	inner inner
	ptr   *inner
	Close func() error
	many  []func() error
	iter  iter.Seq2[int, error]
	seq   func() iter.Seq2[int, error]
	pair  func() (int, error)
}

func (h holder) Emit() error                 { return nil }
func (h *holder) Flush() error               { return nil }
func (h holder) All() iter.Seq2[int, error] { return nil }
func (h holder) self() holder                { return h }

type promoted struct {
	inner
	*holder
}

type box[T any] struct {
	get func() (T, error)
	val T
}

func (b box[T]) Put(T) error  { return nil }
func (b *box[T]) Drop() error { return nil }

func newHolder() holder { return holder{} }

func Fields(a holder, p *holder, q promoted, b box[int]) {
	a.f(1)
	p.f(1)
	a.named()
	a.inner.run()
	a.ptr.run()
	newHolder().f(1)
	newHolder().inner.run()
	(a).f(1)
	(a.f)(1)
	a.many[0]()
	a.Close()
	q.run()
	q.named()
	b.get()
	dep.Hook()
	dep.Registry.Close()
	(&dep.Registry).Run(1)
	go a.f(1)
	defer a.Close()
	defer dep.Hook()
}

func Blank(a holder, b box[int]) {
	_ = a.f(1)
	_, _ = a.pair()
	_, _ = b.get()
	_ = dep.Hook()
	_, _ = a.f(1), a.Emit()
	var _ = a.named()
}

func Ranges(a holder) {
	for range a.iter {
	}
	for range a.seq() {
	}
	for range a.All() {
	}
	for i, _ := range a.seq() {
		_ = i
	}
}

// Methods keep their name, in one of two spellings.
func Methods(a holder, p *holder, q promoted, b box[int]) {
	a.Emit()
	p.Flush()
	q.Emit()
	b.Put(1)
	(&b).Drop()
	box[string]{}.Put("")
	holder.Emit(a)
	(*holder).Flush(p)
	box[int].Put(b, 1)
	dep.Declared()
	newHolder().Emit()
	// The chain is spelled with an empty head when it does not start at an
	// identifier: "." + name, not the qualified name.
	newHolder().self().Emit()
	(a).Emit()
	(a.inner).run()
	os.Stdout.Close()
	(os.Stdout).Close()
	dep.NewOuter().Close()
	dep.NewOuter().Sync()
	io.Closer.Close(nil)
}

type outerField struct{ w holder }

func newField() *outerField { return nil }

func arr() []outerField { return nil }

func Chains() {
	newField().w.Emit()
	arr()[0].w.Emit()
	(*newField()).w.Emit()
	arr()[0].w.f(1)
}

func Constraint[T dep.Closer, U interface{ dep.Outer }](t T, u U) {
	t.Close()
	u.Sync()
	u.Close()
}
