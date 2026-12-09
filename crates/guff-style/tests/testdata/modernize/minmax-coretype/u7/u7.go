package u7

type OnlyInt interface{ ~int }

type MyInt int

func min[T MyInt](a, b T) T {
	if a < b {
		return a
	}
	return b
}


