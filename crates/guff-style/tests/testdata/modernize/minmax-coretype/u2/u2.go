package u2

type OnlyInt interface{ ~int }

type MyInt int

func min[T ~int|~int64](a, b T) T {
	if a < b {
		return a
	}
	return b
}


