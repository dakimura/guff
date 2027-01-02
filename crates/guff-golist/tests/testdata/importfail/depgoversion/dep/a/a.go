package a

type list[T any] []T

func first[T comparable](l list[T]) T { return l[0] }

func F(x []int) int {
	n := 0
	for range 1_0 {
		n += first[int](x) + min(n, first(list[int](x)))
	}
	return n
}
