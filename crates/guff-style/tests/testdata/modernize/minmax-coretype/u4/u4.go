package u4

type OnlyInt interface{ ~int }

type MyInt int

func max[T ~float64](a, b T) T {
	if a > b {
		return a
	}
	return b
}


