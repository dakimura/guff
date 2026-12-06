package p

import (
	"example.com/q"
	"unsafe"
)

type T struct{}
type P *int
type I interface{}
type U unsafe.Pointer
type A = int
type AT = T
type AP = *T
type AI = I
type G[X any] struct{}
type GP[X any] *int
type GI[X any] interface{ m() }
type _Ctype_int int
type GA[X any] = G[X]
type IA = G[int]
type IAP = *G[int]
type IGA = GA[int]
type PIGA = *IGA

func (int) m1()
func (*int) m2()
func (string) m3()
func (error) m4()
func (P) m5()
func (*P) m6()
func (I) m7()
func (*I) m8()
func (U) m9()
func (q.T) m10()
func (*q.T) m11()
func ([]int) m12()
func (map[int]int) m13()
func (func()) m14()
func (*[]int) m15()
func (A) m16()
func (*A) m17()
func (AT) m18()
func (AP) m19()
func (*AP) m20()
func (AI) m21()
func (_Ctype_int) m22()
func (GP[X]) m23()
func (*GP[X]) m24()
func (GI[X]) m25()
func (IA) m27()
func (*IA) m28()
func (GA[X]) m29()
func (T) ok()
func (*T) ok2()
func (struct{}) m30()
func (chan int) m31()
func ([2]int) m32()
func (interface{}) m33()
func (unsafe.Pointer) m34()
func (q.I) m35()
func (Undefined) m36()
func (**T) m37()
func (IAP) m38()
func (*G[int]) m39()
func (x *T, y int) m40()
func (r ***[]int) m41()
func (A, B) m42()
func (IGA) m43()
func (PIGA) m44()
func (*GA[X]) m45()
func (GA[int]) m46()
func (G[X]) ok3()
func (*G[Y]) ok4()
func () m50()
func (a, b T) m51()
func (a, b, c *T) m52()
func (G[[]int]) m53()
func (*G[*int]) m54()
func (H2[X]) m55()
func (G[X, Y]) m56()
func (H2[q.T, Y]) m57()

type H2[X, Y any] struct{}
