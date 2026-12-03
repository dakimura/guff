package p

import (
	"unsafe"
	u2 "unsafe"
)

type S struct {
	a int
	b string
}

type G[T any] struct {
	x T
	y int
}

type Opt func(int)

func arr() [4]int        { return [4]int{} }
func parr() *[4]int      { return &[4]int{} }
func two() (int, string) { return 0, "" }

func lens(s []int, a [3]int, pa *[3]int, m map[string]int, ch chan int, str string, b []byte) {
	_ = len(s)
	_ = cap(s)
	_ = len(a)
	_ = cap(pa)
	_ = len(pa)
	_ = len(m)
	_ = len(ch)
	_ = cap(ch)
	_ = len(str)
	_ = len("abc")
	_ = len(arr())
	_ = cap(arr())
	_ = len(parr())
	_ = len(<-make(chan [2]int))
	_ = len([3]int{len(s)})
	_ = (len)(s)
	_ = ((cap))(s)
	_ = len(b)
	const c = len("xy")
	_ = c
}

func lensGeneric[T ~[]int | ~[]string, M ~map[int]int, A ~[4]int, P ~string | ~[]byte](t T, m M, a A, p P) {
	_ = len(t)
	_ = cap(t)
	_ = len(m)
	_ = len(a)
	_ = len(p)
}

func appends(s []int, b []byte, str string, xs []any, ys []any, opts []Opt) {
	s = append(s)
	s = append(s, 1)
	s = append(s, 1, 2, 3)
	s = append(s, s...)
	b = append(b, str...)
	b = append(b, "lit"...)
	b = append(b, b...)
	b = append(b, 'x')
	xs = append(xs, ys)
	xs = append(xs, ys...)
	xs = append(xs, 1, "a", nil)
	opts = append(opts, func(int) {})
	_ = (append)(s, 1)
	_, _, _, _ = s, b, xs, opts
}

func appendGeneric[S ~[]E, E any](s S, e E) S {
	return append(s, e)
}

func misc(s []int, m map[string]int, ch chan int, f32 float32, f64 float64, c64 complex64, i int, u uint8) {
	_ = copy(s, s)
	_ = copy([]byte{}, "abc")
	delete(m, "k")
	clear(m)
	clear(s)
	close(ch)
	_ = complex(f32, f32)
	_ = complex(f64, 1)
	_ = complex(1, f64)
	_ = complex(1, 2)
	_ = real(c64)
	_ = imag(complex(f64, f64))
	_ = real(1i)
	_ = min(i)
	_ = min(i, 2)
	_ = max(1, 2.5)
	_ = max(f64, 1, 2)
	_ = min(u, 3)
	_ = max("a", "b")
	var sa, sb string
	_ = min(sa, sb)
	_ = make([]int, 3)
	_ = make([]int, 3, 10)
	_ = make([]int, i, u)
	_ = make(map[string]int)
	_ = make(map[string]int, 10)
	_ = make(chan int)
	_ = make(chan int, i)
	_ = new(int)
	_ = new(S)
	_ = new([]int)
	_ = new(i)
	_ = new(42)
	_ = new("s")
	print()
	print(1, "a", 2.5, true, 'r')
	println(i, s)
	println(two())
	_ = recover()
	if i > 0 {
		panic("x")
	}
	if i > 1 {
		panic(i)
	}
	defer recover()
	go println()
}

func ret() int {
	panic(nil)
}

func unsafes(p unsafe.Pointer, s S, ps *S, xs []int, bp *byte, str string, n int, u uint) {
	_ = unsafe.Sizeof(s)
	_ = unsafe.Alignof(s)
	_ = unsafe.Offsetof(s.b)
	_ = unsafe.Add(p, n)
	_ = unsafe.Add(p, 8)
	_ = unsafe.Add(p, u)
	_ = unsafe.Slice(bp, n)
	_ = unsafe.Slice(&xs[0], 3)
	_ = unsafe.SliceData(xs)
	_ = unsafe.String(bp, n)
	_ = unsafe.String(bp, 4)
	_ = unsafe.StringData(str)
	_ = unsafe.StringData("lit")
	_ = u2.Sizeof(n)
	_ = (unsafe.Sizeof)(n)
	_ = unsafe.Offsetof(ps.a)
}

func unsafeGeneric[T any](t T, g G[T], pg *G[T]) {
	_ = unsafe.Sizeof(t)
	_ = unsafe.Alignof(t)
	_ = unsafe.Offsetof(g.y)
	_ = unsafe.Offsetof(g.x)
	_ = unsafe.Sizeof(g)
	_ = unsafe.Offsetof(pg.y)
}

type MyInt int
type MySlice []MyInt

func named(ms MySlice, mi MyInt) {
	ms = append(ms, mi, 2)
	_ = len(ms)
	_ = min(mi, 3)
	_ = make(MySlice, 2)
	_ = new(MyInt)
	_ = ms
}

// A declaration checked lazily from inside len's argument starts from a fresh
// environment: the call in v's initializer does not make len([1]int{v}) a
// value, so the array length stays a constant.
type LazyA [len([1]int{lazyV})]int

var lazyV = arr()[0]

const lazyC = cap([2]int{lazyW})

var lazyW = <-lazyCh
var lazyCh chan int
