// Package noimport reaches sort.Slice only through wrap, so it does not
// import sort directly and sortslice skips it entirely — even the call
// through wrap.Fn, whose callee is a variable anyway.
package noimport

import "example.com/sortslice/wrap"

func F() {
	wrap.Sort(1)
	wrap.Fn(1, func(i, j int) bool { return false })
}
