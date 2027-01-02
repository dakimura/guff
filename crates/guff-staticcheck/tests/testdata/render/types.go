package a

import "bytes"

type G[K comparable, V any] struct {
	k K
	v V
}

const N = 2

func f1() func(int) string                        { return nil }
func f2() func(...any) (int, error)               { return nil }
func f3() struct{ A int }                         { return struct{ A int }{} }
func f4() interface{ M() }                        { return nil }
func f5() G[int, string]                          { return G[int, string]{} }
func f6() []func()                                { return nil }
func f7() map[string]struct{}                     { return nil }
func f8() [N * 2]int                              { return [4]int{} }
func f9() <-chan func()                           { return nil }
func f10() *[]chan<- int                          { return nil }
func f11() func(a, b int, c string) (r1, r2 bool) { return nil }
func f12() chan (<-chan int)                      { return nil }
func f13() [N*2 + 1]int                           { return [5]int{} }
func f14() struct {
	A, B int `json:"x"`
	*bytes.Buffer
} {
	return struct {
		A, B int `json:"x"`
		*bytes.Buffer
	}{}
}
func f15() interface {
	M(int) (string, error)
	error
} {
	return nil
}
func f16() (func(func() int) func() []int) { return nil }

var v1 func(int) string = f1()
var v2 func(...any) (int, error) = f2()
var v3 struct{ A int } = f3()
var v4 interface{ M() } = f4()
var v5 G[int, string] = f5()
var v6 []func() = f6()
var v7 map[string]struct{} = f7()
var v8 [N * 2]int = f8()
var v8b [N*2]int = f8()
var v9 <-chan func() = f9()
var v10 *[]chan<- int = f10()
var v11 func(a, b int, c string) (r1, r2 bool) = f11()
var v12 chan (<-chan int) = f12()
var v13 [N*2 + 1]int = f13()
var v14 struct {
	A, B int `json:"x"`
	*bytes.Buffer
} = f14()
var v15 interface {
	M(int) (string, error)
	error
} = f15()
var v16 func(func() int) func() []int = f16()
var v17 struct {
	// doc of A
	A int // tail of A
} = f3()
var v18 struct{} = struct{}{}
var v19 /* before */ struct{ A int } /* after */ = f3()
var v20 func(
	int,
) string = f1()
var v21 map[string /* key */]struct{} = f7()
var v22 interface{} = any(1)
var v23 (func(int) string) = f1()

func locals() {
	var v1 func(int) string = f1()
	var v3 struct {
		A int
	} = f3()
	var v4 interface {
		M()
	} = f4()
	var v5 G[int,string] = f5()
	var v13 [N*2+1]int = f13()
	var v17 struct {
		// doc of A
		A int // tail of A
	} = f3()
	var v20 func(
		int,
	) string = f1()
	_, _, _, _, _, _, _ = v1, v3, v4, v5, v13, v17, v20
}
