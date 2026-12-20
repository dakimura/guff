package instwrapper

// recursion with own type params
func rec[T any](x T, n int) error {
	if n > 0 {
		return rec(x, 3)
	}
	return nil
}

func UseRec() { _ = rec(1, 3) }

// recursion only, constant arg, never called outside
func rec2[T any](x T, n int) int {
	if n > 0 {
		_ = rec2(x, 4)
		_ = rec2(x, 4)
	}
	return 1
}

// always receives: non-generic caller with generic callee whose param not T
func k[T any](n int) T {
	var z T
	println(n)
	return z
}

func UseK() { _ = k[int](9); _ = k[int](9); _ = k[string](9) }

// result never used / unused params in generic method via method value
type B[T any] struct{}

func (B[T]) bm(n int) error {
	println(n)
	return nil
}

func UseB() {
	f := B[int]{}.bm
	_ = f(1)
	g := B[int].bm
	_ = g(B[int]{}, 2)
}

// generic with multiple results, one always nil, result used
func pair[T any](x T) (int, error) {
	println(x)
	return 1, nil
}

func UsePair() int { n, _ := pair(1); return n }

// generic method called via interface constraint
type I interface{ do(n int) error }

type D struct{}

func (D) do(n int) error { println(n); return nil }

func viaConstraint[T I](t T) { _ = t.do(1) }

func UseVC() { viaConstraint(D{}) }

// generic instance only inside a closure
func incl[T any](x T) error {
	println(x)
	return nil
}

func UseCl() func() {
	return func() { _ = incl(1) }
}

// generic only deferred
func gdef[T any](x T) error {
	println(x)
	return nil
}

func UseDef() { defer gdef(1) }

// generic only via go
func ggo[T any](x T) error {
	println(x)
	return nil
}

func UseGo() { go ggo(1) }

// nested generic types
type W[T any] struct{ v T }

func (w *W[T]) set(v T) error { w.v = v; return nil }

func UseW() { w := &W[int]{}; _ = w.set(1) }

// generic result always same constant
func gconst[T any](x T) int {
	println(x)
	return 7
}

func UseGC() { println(gconst(1)) }
