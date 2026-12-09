package u1

type OnlyInt interface{ ~int }

type MyInt int

func min[T ~int](a, b T) T {
	if a < b {
		return a
	}
	return b
}


