package u3

type OnlyInt interface{ ~int }

type MyInt int

func max[T OnlyInt](a, b T) T {
	if a > b {
		return a
	}
	return b
}


