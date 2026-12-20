// Package up: unparam over generic methods reached through instances, field
// types and method values. Only g3's unused a reports, upstream and here.
package up

type g1[T any] struct{}

func (g1[T]) f(a int, b int) int { return a }

func Use1() int { return g1[int]{}.f(1, 2) + g1[string]{}.f(3, 4) }

type g2[T any] struct{}

func (g2[T]) f(a int, b int) int { return a + b }

func Use2() int { return g2[int]{}.f(1, 2) + g2[int]{}.f(3, 2) }

type g3[T any] struct{ x T }

func (g g3[T]) get(a int) T { return g.x }

type box3 struct{ in g3[int] }

func Reg3() any { return box3{} }

type g4[T any] struct{}

func (*g4[T]) f(a int, b string) int { return a }

func Use4() int { var x g4[int]; h := x.f; return h(1, "a") }

type g5[T any] struct{}

func (g5[T]) f(a int, b string) int { return a }

type ifc interface{ f(int, string) int }

func Use5() ifc { return g5[int]{} }

func gf[T any](a T, b int) T { return a }

func Use6() int { return gf[int](1, 2) + gf(3, 2) }

type g7[T any] struct{}

func (g7[T]) f(a int, b int) int { return a + b }

func Use7() func(g7[int], int, int) int { return g7[int].f }

type g8[T any] struct{}

func (g8[T]) f(a int) (int, error) { return a, nil }

func Use8() int { v, _ := g8[int]{}.f(1); return v }
