package p

type S struct{}

const C = 1

func f[A, B any](a A) {}

func g[T int | string](t T) { t() }

func h[F func() | func(int)](fn F) { fn() }

func k[F func(), G func()](fn F) { fn() }

func _() {
	var i int
	var s S
	_ = i(undefinedZ, _)
	_ = i()
	_ = C()
	_ = s()
	_ = (i)(1)
	_ = f[int, string, bool](undefinedY)
	_ = f[int, string, bool, byte](1)
	_ = f[undefinedT, string](undefinedQ)
	_ = f[int, string]
	x := f[int, string, bool]
	_ = x
	_ = f[int, string, bool, byte]
	var fs []func()
	fs[0, i]()
	_ = nil()
	i()
	defer i()
	_ = i(func() { var unusedA int })
	var pf *func()
	pf()
	(*pf)()
	var e interface{ M() }
	e()
	var m map[string]int
	m["k"](undefinedM)
	_ = f[int, string, bool](func() { var unusedB int })
	f1 := f[int, string]
	f1(1)
	var y int
	i(y)
	g0(i())
	g0(f[int, string, bool](1))
	g0(f[undefinedV, string](1))
	var t, u int
	_ = i(t, u)
}

func g0() {}

func m[F any](fn F) { fn() }

func n[F func() int](fn F) int { return fn() }

func o[F interface{ func() | int }](fn F) { fn(undefinedO) }
