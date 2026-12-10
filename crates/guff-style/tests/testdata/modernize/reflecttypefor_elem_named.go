//go:build go1.26

package elemnamed

// x/tools v0.53 reflecttypefor drops `.Elem()` only when the operand's own
// type has an Elem method: `t.(interface{ Elem() types.Type })`. Pointer,
// slice, array, chan and map types do; a defined type, an alias and a type
// parameter do not, so `reflect.TypeOf(P(nil)).Elem()` keeps its `.Elem()`
// and becomes `reflect.TypeFor[P]().Elem()`. The branch is also syntactic:
// a parenthesis between TypeOf and `.Elem`, or around `.Elem`, turns it off.
//
// Marks: "elem" = rewritten with `.Elem()` dropped, "plain" = rewritten with
// `.Elem()` (if any) kept, "nope" = not reported.

import (
	"net"
	"reflect"
	"sort"
)

type T struct{ x int }
type I interface{ M() }

type P *T
type S []T
type A [2]T
type C chan T
type M map[string]T
type PI *I
type SI []I

type PA = *T
type SA = []T
type PIA = *I
type NA = P
type AA = PA

type GS[X any] []X

func named() {
	_ = reflect.TypeOf(P(nil)).Elem()              // plain
	_ = reflect.TypeOf(S(nil)).Elem()              // plain
	_ = reflect.TypeOf(A{}).Elem()                 // plain
	_ = reflect.TypeOf(C(nil)).Elem()              // plain
	_ = reflect.TypeOf(M(nil)).Elem()              // plain
	_ = reflect.TypeOf(PI(nil)).Elem()             // plain
	_ = reflect.TypeOf(SI(nil)).Elem()             // plain
	_ = reflect.TypeOf(GS[int](nil)).Elem()        // plain
	_ = reflect.TypeOf(GS[I](nil)).Elem()          // plain
	_ = reflect.TypeOf(sort.IntSlice(nil)).Elem()  // plain, golden only (the unit test has no stdlib)
	_ = reflect.TypeOf(net.IP(nil)).Elem()         // plain, golden only
	_ = reflect.TypeOf([]GS[int](nil)).Elem()      // elem
	_ = reflect.TypeOf(map[string]P(nil)).Elem()   // elem
	_ = reflect.TypeOf((*PI)(nil)).Elem()          // elem
}

func aliases() {
	_ = reflect.TypeOf(PA(nil)).Elem()   // plain
	_ = reflect.TypeOf(SA(nil)).Elem()   // plain
	_ = reflect.TypeOf(PIA(nil)).Elem()  // plain
	_ = reflect.TypeOf(NA(nil)).Elem()   // plain
	_ = reflect.TypeOf(AA(nil)).Elem()   // plain
	_ = reflect.TypeOf((PA)(nil)).Elem() // plain
	_ = reflect.TypeOf((*PA)(nil)).Elem() // elem
}

func values() {
	var p P
	var pa PA
	_ = reflect.TypeOf(p).Elem()  // nope
	_ = reflect.TypeOf(pa).Elem() // nope
	_ = reflect.TypeOf(p)         // nope
}

func plain() {
	_ = reflect.TypeOf(P(nil))           // plain
	_ = reflect.TypeOf(PA(nil))          // plain
	_ = reflect.TypeOf((*T)(nil)).Elem() // elem
	_ = reflect.TypeOf((*I)(nil)).Elem() // elem
}

func parens() {
	_ = (reflect.TypeOf((*I)(nil))).Elem() // plain
	_ = (reflect.TypeOf((*T)(nil))).Elem() // plain
	_ = (reflect.TypeOf((*I)(nil)).Elem)() // plain
	_ = (reflect.TypeOf(P(nil)).Elem)()    // plain
}

func tparams[X any, PX *int, SX ~[]int]() {
	_ = reflect.TypeOf((*X)(nil)).Elem() // elem
	_ = reflect.TypeOf(PX(nil)).Elem()   // nope
	_ = reflect.TypeOf(SX(nil)).Elem()   // nope
	_ = reflect.TypeOf([]X(nil)).Elem()  // elem
	_ = reflect.TypeOf(PX(nil))          // nope
}
