// Conversions between structs pair the fields, whoever declared the struct.
package convs

import "image"

// conv

type AConv struct{ x, y int }

type BConv struct{ x, y int }

func FConv(a AConv) any { _ = a.x; return BConv(a) }

// convanon

type AConvanon struct{ x, y int }

func FConvanon(a AConvanon) any { return struct{ x, y int }(a) }

// convanon2

type AConvanon2 struct{ x, y int }

func FConvanon2(a struct{ x, y int }) any { return AConvanon2(a) }

// convanondead

type AConvanondead struct{ x, y int }

func deadConvanondead(a struct{ x, y int }) any { return AConvanondead(a) }

func FConvanondead(AConvanondead) {}

// convdef

type AConvdef struct{ x, y int }

type CConvdef struct{ x, y int }

type BConvdef AConvdef

func FConvdef(c CConvdef) any { _ = c.x; return BConvdef(c) }

// convdefsame

type AConvdefsame struct{ x, y int }

type BConvdefsame AConvdefsame

func FConvdefsame(a AConvdefsame) any { return BConvdefsame(a) }

// convptr

type AConvptr struct{ x, y int }

type BConvptr struct{ x, y int }

func FConvptr(a *AConvptr) any { _ = a.x; return (*BConvptr)(a) }

// convgen

type AConvgen[P any] struct{ x, y P }

type BConvgen struct{ x, y int }

func FConvgen(a AConvgen[int]) any { _ = a.x; return BConvgen(a) }

// convgen2

type AConvgen2[P any] struct{ x, y P }

type BConvgen2[P any] struct{ x, y P }

func FConvgen2[Q any](a AConvgen2[Q]) any { _ = a.x; return BConvgen2[Q](a) }

// convtp

type AConvtp struct{ x, y int }

type BConvtp struct{ x, y int }

func FConvtp[P AConvtp](a P) any { return BConvtp(a) }

func GConvtp(b BConvtp) { _ = b.x; FConvtp(AConvtp{}) }

// convlocal

func FConvlocal() any {
	type A struct{ x, y int }
	type B struct{ x, y int }
	var a A
	_ = a.x
	return B(a)
}

// convnest

type AConvnest struct {
	in struct{ q int }
	z  int
}

type BConvnest struct {
	in struct{ q int }
	z  int
}

func FConvnest(a AConvnest) any { _ = a.z; return BConvnest(a) }

// convembed

type eConvembed struct{ q int }

type AConvembed struct{ eConvembed }

type BConvembed struct{ eConvembed }

func FConvembed(a AConvembed) any { _ = a.q; return BConvembed(a) }

// convdeadsrc

type AConvdeadsrc struct{ x, y int }

type BConvdeadsrc struct{ x, y int }

func deadConvdeadsrc(a AConvdeadsrc) any { return BConvdeadsrc(a) }

func FConvdeadsrc(a AConvdeadsrc, b BConvdeadsrc) any { return a.x }

// convvar

type AConvvar struct{ x, y int }

type BConvvar struct{ x, y int }

var aConvvar AConvvar

var bConvvar = BConvvar(aConvvar)

func FConvvar() any { return bConvvar.y }

// convext

type ptConvext struct{ X, Y int }

func FConvext(p image.Point) any { return ptConvext(p) }

// convanonvar

type AConvanonvar struct{ x, y int }

var vConvanonvar struct{ x, y int }

func FConvanonvar() any { return AConvanonvar(vConvanonvar) }

// convanondeadvar

type AConvanondeadvar struct{ x, y int }

var vConvanondeadvar struct{ x, y int }

func deadConvanondeadvar() any { return AConvanondeadvar(vConvanondeadvar) }

func FConvanondeadvar(a AConvanondeadvar) any { return a.x }

// convanonfld

type WConvanonfld struct{ in struct{ x, y int } }

type AConvanonfld struct{ x, y int }

func FConvanonfld(w WConvanonfld) any { return AConvanonfld(w.in) }

// convanonalias

type SConvanonalias = struct{ x, y int }

type AConvanonalias struct{ x, y int }

func FConvanonalias(s SConvanonalias) any { return AConvanonalias(s) }

// convanongen

type AConvanongen struct{ x, y int }

func FConvanongen[P any](v struct{ x, y P }) any { return v.x }

func GConvanongen(v struct{ x, y int }) AConvanongen { FConvanongen(v); return AConvanongen(v) }

// tag

type ATag struct {
	x int `a:"b"`
	y int
}

type BTag struct{ x, y int }

func FTag(a ATag) any { return BTag(a) }

func GTag(b BTag) any { return b.y }

// anondeep

type AAnondeep struct{ in struct{ q leafAnondeep } }

type leafAnondeep struct{ z int }

func FAnondeep(a AAnondeep) any { return struct{ in struct{ q leafAnondeep } }(a) }

// convunder

type AConvunder struct{ x, y int }

func FConvunder(a AConvunder) any { f := func(s struct{ x, y int }) int { return s.x }; return f(a) }
