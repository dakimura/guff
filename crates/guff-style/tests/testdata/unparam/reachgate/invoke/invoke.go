// Package invoke has only wrappers of interface methods, which invoke: no
// static callee, so `(t).m` keeps its four constant call sites.
package invoke

type mer interface{ m(a int) int }

type t struct{}

func (t) m(a int) int { return a * 2 }

func use() int { var d t; return d.m(1) + d.m(1) + d.m(1) + d.m(1) }

func bound(i mer) func(int) int { return i.m }

func thunk() bool { return mer.m != nil }
