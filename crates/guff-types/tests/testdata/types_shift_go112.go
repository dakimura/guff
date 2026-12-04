package p

func h() {
	var (
		i  int
		u  uint
		i8 int8
	)
	_ = u << i
	_ = 1 << i8
	_ = u << 1
	_ = u << int(2)
	i <<= i
}
