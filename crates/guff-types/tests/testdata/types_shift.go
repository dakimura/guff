package p

type I8 int8

func f() {
	var (
		i  int
		u  uint
		i8 int8
		f  float64
		s  string
		c  complex128
	)

	// lhs not an integer
	_ = 1.5 << 2
	_ = "a" << 1
	_ = f << 1
	_ = s >> u
	_ = c << 1
	_ = 1.1 << u
	_ = (1 + 2i) << 3
	_ = 2.0 << 3
	_ = 1.0 << u
	_ = true << 1

	// negative counts
	_ = 1 << -1
	_ = i << -1
	_ = i >> -2.0
	_ = 1 << -1.5

	// non-integer counts
	_ = 1 << 1.5
	_ = i << 1.5
	_ = 1 << "a"
	_ = i << s
	_ = i << f
	_ = 1 << f
	_ = i << c

	// signed counts are fine since go1.13
	_ = i << i
	_ = u >> i8

	// constant shift bounds
	_ = 1 << 1000000
	_ = 1 << 1074
	_ = 1 << 1075
	_ = 0 << 1075
	const k = 1 << 63 << 1
	_ = k

	// overflow
	_ = int8(1) << 8
	_ = I8(1) << 7
	_ = uint8(1) << 8
	_ = 1 << 600

	// untyped constant lhs, non-constant count
	var g float64 = 1 << u
	var h int = 1.0 << u
	var j float32 = 2 >> i
	_, _, _ = g, h, j
	_ = 1<<u + f
	_ = 1<<u + i

	// typed count constants
	_ = 1 << uint(3)
	_ = i << int8(-1)
	_ = i << uint8(300)

	// assign ops
	i <<= 1.5
	f <<= 2
	u >>= -1
	i <<= s
}
