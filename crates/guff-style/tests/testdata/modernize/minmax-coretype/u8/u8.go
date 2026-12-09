package u8

type R rune

func min[T R | int32](a, b T) T {
	if a < b {
		return a
	}
	return b
}
