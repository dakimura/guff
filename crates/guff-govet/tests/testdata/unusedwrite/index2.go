package a

// More index shapes: calls of every callee kind, named and asserted types,
// and a φ that only a DebugRef reads. upstream's buildssa has no DebugRefs,
// so lift drops that φ and it takes no register number; guff's buildir is
// built with GLOBAL_DEBUG. A conversion from a type parameter is a
// MultiConvert when its terms convert differently (`int(i)` for
// `~int | ~int8`), printed with the term cross product, and a changetype
// when every term is a change of type (`int(i)` for `~int`).

func debugOnlyPhi(b bool, i int) {
	j := 0
	if b {
		j = 1
	}
	_ = j
	var a [8]int
	a[i*2-1] = 1
}

func G[T any](x T) int { return 0 }

func instCall(x int) {
	var a [8]int
	a[G[int](x)] = 1
}

type R2 struct{}

func (R2) M() int { return 0 }

func methodCall(r R2) {
	var a [8]int
	a[r.M()] = 1
}

func closureCall() {
	f := func() int { return 1 }
	var a [8]int
	a[f()] = 1
}

func litCall() {
	var a [8]int
	a[func() int { return 1 }()] = 1
}

type IN interface{ N() int }

func invokeCall(i IN) {
	var a [8]int
	a[i.N()] = 1
}

type MyInt int

func named(m MyInt) {
	var a [8]int
	a[m] = 1
	var b [8]int
	b[MyInt(3)] = 1
}

func assertIdx(v any) {
	var a [8]int
	a[v.(int)] = 1
}

func commaOk(m map[int]int) {
	v, _ := m[1]
	var a [8]int
	a[v] = 1
}

func debugOnlyPhiLoop(n int, i int) {
	k := 0
	for n > 0 {
		k = n
		n--
	}
	_ = k
	var a [8]int
	a[i+n] = 1
}

func debugOnlyPhiChain(b, c bool, i int) {
	j := 0
	if b {
		j = 1
	}
	if c {
		j = 2
	}
	_ = j
	x := i * 3
	var a [8]int
	a[x-1] = 1
}

type TI interface{ ~int | ~int8 }

func multiConvert[T TI](i T) {
	var a [8]int
	a[int(i)] = 1
	var b [8]int
	b[int(i)+1] = 1
}

func multiConvertTo[T TI](i int) {
	var a [8]T
	a[i] = T(i)
	var b [8]int
	b[T(i)] = 1
}

func changeType[T ~int](i T) {
	var a [8]int
	a[int(i)] = 1
}
