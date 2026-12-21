package gocritic

// hugeParam, rangeValCopy and rangeExprCopy ask `CheckerContext.SizeOf`, which
// has no answer for a type parameter, for a generic type (instantiated or not)
// and for a type whose layout depends on a type parameter.

type big [128]byte

type bigStruct struct {
	a, b, c, d string
	e          [100]int
}

type gen[T any] struct {
	v [100]int
	t T
}

type genPtr[T any] struct {
	v [100]int
	p *T
}

type holdsGen struct {
	g gen[int64]
	n int32
}

type embedsGen struct {
	gen[string]
}

type aliasGen = gen[int]

type aliasBig = bigStruct

type genSlice[T any] []T

func sizePlain(a big, b bigStruct, c [10]string, d *bigStruct, e []bigStruct, f [9]int, _ big) {}

func sizeVariadic(a ...bigStruct) {}

func (b bigStruct) sizeRecv(c bigStruct) {}

func (bigStruct) sizeRecvUnnamed(bigStruct) {}

func (g gen[T]) sizeGenRecv(h gen[T], i gen[int], j *gen[T]) {}

func (b bigStruct) String() string { return "" }

func (b big) String(x big) string { return "" }

func (b *holdsGen) String() (s string) { return "" }

func (b holdsGen) Strings() string { return "" }

func sizeGeneric[T any, A [100]int](a T, b [100]T, c gen[T], d gen[int], e A, f [100]*T, g struct {
	v [100]int
	t T
}, h struct {
	v [100]int
	p *T
}, i [0]T, j [100][]T, k [2]gen[int], l [2]gen[T], m [2]genPtr[T], n [100]genSlice[T]) {
}

func sizeAliases(a aliasGen, b aliasBig, c holdsGen, d embedsGen, e [2]gen[int], f gen[int], g interface{}, h struct {
	x gen[int]
}) {
}

func sizeRangeVal[T any](a []big, b []bigStruct, c []gen[int], d []aliasGen, e []T, f [][200]T, g []struct {
	v [200]int
	t T
}, h []holdsGen, m map[string]bigStruct) {
	for _, x := range a {
		_ = x
	}
	for _, x := range b {
		_ = x
	}
	for _, x := range c {
		_ = x
	}
	for _, x := range d {
		_ = x
	}
	for _, x := range e {
		_ = x
	}
	for _, x := range f {
		_ = x
	}
	for _, x := range g {
		_ = x
	}
	for _, x := range h {
		_ = x
	}
	for _, x := range m {
		_ = x
	}
	for _, _ = range b {
	}
	for i, _ := range b {
		_ = i
	}
	for _, (_) = range b {
	}
	var y bigStruct
	for _, y = range b {
	}
	var ys [3]bigStruct
	for _, ys[0] = range b {
	}
	_, _ = y, ys
	for i := range b {
		_ = i
	}
}

type bigArr [200]int

type bigArrAlias = [200]int

type holdsArr struct{ arr [200]int }

func sizeArr() [200]int { return [200]int{} }

func sizeRangeExpr[T any](t [200]T, h holdsArr, hs []holdsArr, p *holdsArr, pp *[200]int) {
	var a [200]int
	for i, x := range a {
		_, _ = i, x
	}
	for _, x := range a {
		_ = x
	}
	for i := range a {
		_ = i
	}
	for i, _ := range a {
		_ = i
	}
	var b bigArr
	for _, x := range b {
		_ = x
	}
	var c bigArrAlias
	for _, x := range c {
		_ = x
	}
	for _, x := range t {
		_ = x
	}
	for _, x := range h.arr {
		_ = x
	}
	for _, x := range hs[len(hs)-1].arr {
		_ = x
	}
	for _, x := range p.arr {
		_ = x
	}
	for _, x := range *pp {
		_ = x
	}
	for _, x := range (a) {
		_ = x
	}
	for _, x := range pp {
		_ = x
	}
	for _, x := range sizeArr() {
		_ = x
	}
	for _, x := range [200]int{} {
		_ = x
	}
	for _, x := range func() *holdsArr { return p }().arr {
		_ = x
	}
	m := map[string]*holdsArr{}
	for _, x := range m["a"+"b"].arr {
		_ = x
	}
	for _, x := range m[string([]byte{1,2})].arr {
		_ = x
	}
	for _, x := range m[string([]byte{ // comment
		1, 2})].arr {
		_ = x
	}
	var small [10]int
	for _, x := range small {
		_ = x
	}
}
