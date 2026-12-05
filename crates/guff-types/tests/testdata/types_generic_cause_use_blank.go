package p

type N struct{}

type G[P any] struct{ f P }

type G2[P, Q any] struct{}

// genericType's cause: instantiatedType reports it as an invalid operation
// on the whole index expression.
var _ int[int]
var _ N[int]
var _ N[int, string]
var _ []N[int]
var _ map[string]N[int]
var _ G[N[int]]

type T1 int[int]
type T2 N[string]
type T3 struct{ f N[int] }

func _() {
	_ = int[0]
	_ = (int)[0]
	_ = N[int]{}
	_ = N[int](nil)
	_ = N[int, string](nil)
	var _ = func(N[int]) {}
	_ = []N[int]{}
}

// genericType's cause: the receiver reports it on its own.
func (N[T]) m1()  {}
func (*N[T]) m2() {}
func (n N[_]) m3() {}

type M int

func (M[T, U]) m4() {}

// Undefined or invalid bases report nothing more.
var _ undefinedT[int]
var _ = G[int][int]{}


// check.use skips the blank identifier (also when parenthesized).
func _() {
	undefinedFn(_)
	undefinedFn((_))
	undefinedFn(_, 1, (_))
	undefinedFn(_ + 1)
	_ = undefinedX[_]
	_ = undefinedX[_, _]
	_ = undefinedX[_:_]
	_ = undefinedX[1:_:_]
	_ = undefinedT{_, 1}
	_ = undefinedT{f: _}
	_ = []undefinedT{_}
	undefinedV = _
	undefinedV, undefinedW = _, _
	var x int
	x.undefinedM(_)
	_ = x
}

// typInternal's default arm: "%s is not a type", then check.use of the
// expression (so `_` inside it reports and an undefined name too).
var gv int

func _() {
	_ = G[gf()]{}
	_ = G[undefinedA + _]{}
	_ = G[1]{}
	_ = G[(gf())]{}
	_ = G[[]int{}]{}
	_ = G[func() {}]{}
	_ = G["s"]{}
	_ = G[-gv]{}
	_ = G[_]{}
	_ = G[gv](nil)
	_ = G[*gv]{}
	_ = make(gf(), 1)
	_ = make(gf() + undefinedB)
}

func gf() int { return 0 }

// Probing a value as a type must not evaluate it twice: the function
// literal's body reports its error once, in new(x) and as a callee.
func _() {
	_ = new(func() int { var unused int; return 0 }())
	_ = func() int { var unused2 int; return 0 }()
	_ = (func() int { var unused3 int; return 0 })()
	_ = new(gv + undefinedC)
}

// `.(type)` outside a type switch is BadTypeKeyword at the assertion.
var ga any

func _() {
	gh[ga.(type)]()
	_ = G[ga.(type)]{}
}

func gh[P any]() {}

// The probe must not evaluate a value twice through an instantiation's base,
// its type arguments, or a selector's base either.
type S2 struct{ m func() }

func getFns(f func()) []func() { return []func(){f} }
func getS(f func()) []S2       { return nil }

func _() {
	(getFns(func() { var unused4 int })[0])()
	_ = new(getS(func() { var unused5 int })[0])
	(getS(func() { var unused6 int })[0].m)()
	(G[func() int { var unused7 int; return 0 }()])(nil)
	_ = new(G[func() int { var unused8 int; return 0 }()])
	(getFns(nil)[1:][0])()
}
