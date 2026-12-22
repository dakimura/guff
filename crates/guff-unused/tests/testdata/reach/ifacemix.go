package ifacemix

import (
	"go/ast"
	"sync"
)

type runner interface{ run() }

// Recursive embedding.
type loop struct {
	*loop
	*back
}
type back struct{ *loop }

func (*back) run() {}

// The defined types over one struct share its fields.
type core struct{}

func (core) run() {}

type written struct{ core }
type over written
type overOver over

// An alias in the middle.
type coreAlias = core2
type core2 struct{}

func (core2) run() {}

type viaAlias struct{ coreAlias }

type anon = struct{ core3 }
type core3 struct{}

func (core3) run() {}

type viaAnon struct{ anon }

// Imported types.
type embedsImported struct{ sync.Mutex }
type embedsNode struct{ ast.Node }
type embedsHidden struct{ sync.WaitGroup }

func (*embedsHidden) Add(int)   {}
func (*embedsHidden) Done()     {}
func (*embedsHidden) Wait()     {}
func (*embedsHidden) Go(func()) {}

// A pointer receiver behind a value, and the other way round.
type valIn struct{}

func (valIn) run() {}

type ptrOut struct{ *valIn }

type ptrIn struct{}

func (*ptrIn) run() {}

type valOut struct{ ptrIn }

// Types with other underlying types.
type fn func()

func (fn) run() {}

type list []int

func (*list) run() {}

type table map[string]int

func (table) run() int { return 0 }

type ptrTo *core4
type core4 struct{}

func (core4) run() {}

// The interface mentions the type itself, or another interface.
type node interface {
	next() node
	eq(node) bool
	visit(func(node) (runner, error))
}

type goodNode struct{}

func (*goodNode) next() node                             { return nil }
func (*goodNode) eq(node) bool                           { return false }
func (*goodNode) visit(func(n node) (r runner, e error)) {}

type badNode struct{}

func (*badNode) next() *badNode                   { return nil }
func (*badNode) eq(*badNode) bool                 { return false }
func (*badNode) visit(func(node) (runner, error)) {}

// The self-referential constraint.
type equaler[T any] interface{ equal(T) bool }

type selfEq struct{}

func (selfEq) equal(selfEq) bool { return true }

func Same[T equaler[T]](a, b T) bool { return a.equal(b) }

type cmp[A, B any] interface{ conv(A, A) B }

type goodCmp struct{}

func (goodCmp) conv(int, int) string { return "" }

type badCmp struct{}

func (badCmp) conv(int, string) string { return "" }

// Generic types against plain and generic interfaces.
type store[K comparable, V any] struct{ m map[K]V }

func (s *store[K, V]) get(k K) V { return s.m[k] }
func (s *store[K, V]) all() []V  { return nil }

type getter interface{ get(string) int }
type lister[T any] interface{ all() []T }
type badLister[T any] interface{ all() map[string]T }

type inst struct{ store[string, int] }
type wrongInst struct{ store2[string, int] }

type store2[K comparable, V any] struct{ m map[K]V }

func (s *store2[K, V]) get2(k K) V { return s.m[k] }

type getter2 interface{ get2(int) int }

type defInst store3[int]
type store3[T any] struct{ inner3[T] }
type inner3[T any] struct{ v T }

func (inner3[T]) run() {}

func Local[T any]() any {
	type gen struct{ inner4[T] }
	return gen{}
}

type inner4[T any] struct{ v T }

func (inner4[T]) run() {}

func Live() []any {
	return []any{
		loop{}, overOver{}, viaAlias{}, viaAnon{}, embedsImported{},
		&embedsNode{}, &embedsHidden{}, ptrOut{}, valOut{}, fn(nil), list{},
		table{}, ptrTo(nil), &goodNode{}, &badNode{}, selfEq{}, goodCmp{},
		badCmp{}, &store[string, int]{}, inst{}, wrongInst{}, defInst{},
	}
}
