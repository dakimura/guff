// Shapes for the shared AST walk in unused's `run` (V9-41): one walk per
// declaration feeds the interface-method, write-position, local-declaration and
// struct-spec collectors, and the generic-interface prune belongs to the first
// alone.
//
//   - `inIface` sits under a generic interface. The prune must not hide it from
//     the struct-field collector: upstream reports `deadF`.
//   - `litLocal` and its consts are declared in a package-level function
//     literal, which is not a FuncDecl: they are not local candidates.
//   - `nested` is declared in a function literal inside a FuncDecl, which is.

package p

import "unsafe"

var pkgFn = func() int {
	type litLocal struct{ dead int }
	const (
		c1 = 1
		c2 = 2
	)
	return litLocal{}.dead + c1
}

var _ = pkgFn

type G[T any] interface {
	M() [unsafe.Sizeof(func() {
		type inIface struct{ deadF int }
		var w int
		w = 3
		_ = inIface{}
		_ = w
	})]int
}

var _ G[int]

func F() {
	type used struct {
		a int
		b int
	}
	const (
		k1 = iota
		k2
	)
	type unusedLocal struct{ z int }
	u := used{}
	_ = u.a
	_ = k1
	go func() {
		type nested struct{ q int }
		_ = nested{}.q
	}()
}

var written int

func W() { written = 1 }
