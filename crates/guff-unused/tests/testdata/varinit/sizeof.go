// A function literal in a constant expression, a type, or a local declaration.
package sizeof

import "unsafe"

const c1 = unsafe.Sizeof(func() { type gone1 int })

const C2 = unsafe.Sizeof(func() { type gone2 int })

type t3 [unsafe.Sizeof(func() { type gone3 int })]int

type T4 [unsafe.Sizeof(func() { type gone4 int })]int

type T5 struct {
	F [unsafe.Sizeof(func() { type gone5 int })]int
	g [unsafe.Sizeof(func() { type gone6 int })]int
}

func F6() {
	const dead = unsafe.Sizeof(func() { type gone7 int })
	const live = unsafe.Sizeof(func() { type gone8 int })
	_ = live
	type arr [unsafe.Sizeof(func() { type gone9 int })]int
	const after = 1
}

var V7 [unsafe.Sizeof(func() { type gone10 int })]int
