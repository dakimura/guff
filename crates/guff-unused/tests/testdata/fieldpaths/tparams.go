// Type parameters stand for their core type.
package tparams

import "unsafe"

// unest

type leafUnest struct{ v, w int }

type AUnest struct {
	l leafUnest
	k int
}

func FUnest(a *AUnest) unsafe.Pointer { return unsafe.Pointer(a) }

// unamedptr

type leafUnamedptr struct{ v, w int }

type upUnamedptr unsafe.Pointer

func FUnamedptr(a *leafUnamedptr) any { return upUnamedptr(a) }

// unamedptr2

type leafUnamedptr2 struct{ v, w int }

type plUnamedptr2 *leafUnamedptr2

func FUnamedptr2(a plUnamedptr2) any { return unsafe.Pointer(a) }

// utparam

type leafUtparam struct{ v, w int }

func FUtparam[P leafUtparam](a *P) any { return unsafe.Pointer(a) }

func GUtparam(l *leafUtparam) { FUtparam(l) }

// utptr

type leafUtptr struct{ v, w int }

func FUtptr[P *leafUtptr](a P) any { return unsafe.Pointer(a) }

func GUtptr(l *leafUtptr) { FUtptr(l) }

// utun

type leafUtun struct{ v, w int }

func FUtun[P *leafUtun | unsafe.Pointer](a P) any { return unsafe.Pointer(a) }

func GUtun(l *leafUtun) { FUtun(l) }

// tplit

type TTplit struct{ f, g int }

func FTplit[P TTplit]() any { return P{f: 1} }

var _ = FTplit[TTplit]

// tplitun

type TTplitun struct{ f, g int }

func FTplitun[P TTplitun]() any { return P{1, 2} }

var _ = FTplitun[TTplitun]

// tplittilde

func FTplittilde[P ~struct{ f, g int }]() any { return P{1, 2} }

type TTplittilde struct{ f, g int }

var _ = FTplittilde[TTplittilde]

// tplitptr

type TTplitptr struct{ f, g int }

func FTplitptr[P TTplitptr]() any { return []*P{{1, 2}} }

var _ = FTplitptr[TTplitptr]

// unusedtp

type TUnusedtp struct{ f, g int }

func FUnusedtp[P TUnusedtp | struct{ f, g int }]() any { return P{f: 1} }

var _ = FUnusedtp[TUnusedtp]

// un1

type AUn1 struct{ x, y int }

type CUn1 struct{ x, y int }

func FUn1[P AUn1 | CUn1]() any { return P{1, 2} }

func GUn1() { FUn1[AUn1](); FUn1[CUn1]() }

// un2

type AUn2 struct{ x, y int }

type CUn2 struct{ x, y int }

type DUn2 struct{ x, y int }

func FUn2[P AUn2 | CUn2](p P) any { return DUn2(p) }

func GUn2() { FUn2(AUn2{}); FUn2(CUn2{}) }

func HUn2(d DUn2) any { return d.x }

// un3

type AUn3 struct{ x, y int }

type CUn3 struct {
	x int
	z int
}

type csUn3 interface{ AUn3 | CUn3 }

func FUn3[P csUn3](p *P) any { return p }

// un4

type leafUn4 struct{ v, w int }

type AUn4 struct{ x leafUn4 }

type CUn4 struct{ x leafUn4 }

func FUn4[P AUn4 | CUn4](p *P) any { return unsafe.Pointer(p) }

// un5

type leafUn5 struct{ v, w int }

func FUn5[P ~unsafe.Pointer](p P) any { return (*leafUn5)(p) }

// un6

type leafUn6 struct{ v, w int }

type AUn6 struct{ l leafUn6 }

func FUn6[P AUn6](p *P) any { return unsafe.Pointer(p) }

// un7

type AUn7 struct{ x, y int }

func FUn7[P AUn7]() any { return P{1, 2} }

// un8

type AUn8 struct{ x, y int }

type BUn8 struct{ x, y int }

func FUn8[P AUn8](p P, b BUn8) any { _ = b.x; return BUn8(p) }

// un9

type eUn9 struct{ x, y int }

type AUn9 struct{ eUn9 }

func FUn9[P AUn9]() any { return P{x: 1} }
