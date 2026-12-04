package p

type MyInt int

func recover2() any { return nil }

func f[T ~int | ~string, U ~int](x T, u U) {
	_ = x + 1
	_ = x + "a"
	_ = u + "a"
	_ = u + 1.5
}

func g() {
	var p *int
	var i any
	var s string
	var b byte
	var n int
	var n64 int64
	var m MyInt
	var sl []int
	var fn func()
	var mp map[int]int
	var bo bool
	var e error
	var ch chan int
	_ = "a" + 1
	_ = 1 + "a"
	_ = true + 1
	_ = "a" + true
	_ = nil + 1
	_ = p + 1
	_ = i + 1
	_ = s + 1
	_ = b + "x"
	_ = n + n64
	_ = m + n
	_ = sl + sl
	_ = recover() + 1
	_ = fn + fn
	_ = mp + mp
	_ = bo && 1
	_ = bo + bo
	_ = s - s
	_ = e + nil
	_ = p + nil
	_ = ch + ch
	_ = 1.5 % 2
	_ = n % 1.5
	_ = s * 2
	_ = n / 0
	_ = 1 / 0
	_ = (n + n64) * 2
	_ = n + n64 + n
	_ = 'a' + "b"
	_ = 1 << 2 + "a"
	n += "a"
	n += n64
	s -= "x"
	s += 1
	p += 1
	bo += bo
	_ = n &^ 1.5
	_ = 1.5 &^ 1
	_ = !n
	_ = -s
	_ = ^1.5
	_ = i == 1
	_ = n == n64
	_ = s < 1
	_ = sl == sl
	_ = p == nil
	_ = nil == nil
	_ = fn == fn
	_ = mp < mp
	_ = 1 + nil
	_ = i + nil
	_ = recover2() + "s"
	_ = 1 + 'a' + "c"
}

type Mixed interface{ ~[]int | ~int }

func f1[T Mixed](v T) bool      { return v == nil }
func f2[T any](v T) bool        { return v == nil }
func f3[T comparable](v T) bool { return v == nil }
func f4[T any](a, b T) bool     { return a == b }
func f5[T any](a, b T) bool     { return a < b }
func f6[T any](a T, n int) bool { return n < a }
func f7[T ~int](a T) bool       { return a < 1 }

type S struct{ s []int }
type A [2][]int
type E interface{ ~int; m() }

func g2() {
	var s1, s2 S
	var a1, a2 A
	var sl []int
	var n int
	var st string
	var fl float64
	var ch chan int
	var rch <-chan int
	var i any
	var p *int
	_ = s1 == s2
	_ = a1 == a2
	_ = s1 != s2
	_ = sl < sl
	_ = ch == rch
	_ = ch < ch
	_ = i == sl
	_ = sl == i
	_ = i < i
	_ = p < p
	_ = n == st
	_ = 1 == "a"
	_ = nil != nil
	_ = fl < nil
	_ = sl == nil
	_ = i == 1
	_ = 1 < true
	switch n {
	case "a":
	case 1.5:
	case nil:
	}
	switch {
	case 1:
	case n:
	}
	switch sl {
	case nil:
	case sl:
	}
	switch st {
	case n:
	}
	n++
	st++
	n += 1.5
	var b byte
	b += 300
	_ = 1 << 2 + "a"
	_ = n == 1.5
}

type MyInt8 int8
type I3 interface{ M() }

func g3[T ~int8](t T) {
	var e error
	var v MyInt8
	var i I3
	_ = e == "x"
	_ = v == 1000
	_ = i == 1
	_ = min(1, "a")
	_ = max(v, 1.5)
	_ = min(1, 2, "b")
	_ = t == 1000
	_ = (*int)(nil)
	var s string
	_ = min(s, 1)
}
