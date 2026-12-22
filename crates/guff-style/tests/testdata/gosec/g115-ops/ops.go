package g115ops

func shiftStraight(b []byte, x uint64) {
	b[0] = byte(x)
	x >>= 8
	b[1] = byte(x)
	x >>= 48
	b[2] = byte(x)
}

func addAssign(b []byte) {
	x := uint32(0)
	for i := range b {
		x += 2
		b[i] = byte(x)
	}
}

func addAssignBig(b []byte) {
	x := uint32(0)
	for i := range b {
		x += 100
		b[i] = byte(x)
	}
}

func addAssignVar(b []byte, n uint32) {
	x := uint32(0)
	for i := range b {
		x += n
		b[i] = byte(x)
	}
}

func subAssign(b []byte) {
	x := 100
	for i := range b {
		x -= 2
		b[i] = byte(x)
	}
}

func mulAssign(b []byte) {
	x := uint32(1)
	for i := range b {
		x *= 2
		b[i] = byte(x)
	}
}

func quoAssign(b []byte, x uint32) {
	for i := range b {
		b[i] = byte(x)
		x /= 256
	}
	x /= 1 << 24
	b[0] = byte(x)
}

func remAssign(b []byte, x uint32) {
	x %= 256
	b[0] = byte(x)
	for i := range b {
		x %= 10
		b[i] = byte(x)
	}
}

func remAssignSigned(b []byte, x int) {
	x %= 256
	b[0] = byte(x)
}

func andAssign(b []byte, x uint32) {
	x &= 0xff
	b[0] = byte(x)
}

func andAssignBig(b []byte, x uint32) {
	x &= 0xfff
	b[0] = byte(x)
}

func andNotAssign(b []byte, x uint32) {
	x &^= 0xffffff00
	b[0] = byte(x)
}

func orAssign(b []byte, x uint32) {
	x &= 0x0f
	x |= 0x10
	b[0] = byte(x)
}

func guarded(b []byte, x int) {
	x++
	if x >= 0 && x < 255 {
		b[0] = byte(x)
	}
	x--
	if x < 255 {
		b[1] = byte(x)
	}
	x += 3
	if x > 10 {
		b[2] = byte(x)
	}
}

func guardedBefore(b []byte, x uint32) {
	if x > 200 {
		return
	}
	x += 10
	b[0] = byte(x)
	x += 100
	b[1] = byte(x)
	x -= 100
	b[2] = byte(x)
	x <<= 1
	b[3] = byte(x)
}

type state struct {
	n   uint32
	arr [4]uint32
}

func field(b []byte, s *state) {
	s.n >>= 24
	b[0] = byte(s.n)
	s.n++
	b[1] = byte(s.n)
	s.arr[1] &= 0xff
	b[2] = byte(s.arr[1])
}

func captured(b []byte) {
	x := uint32(0)
	f := func() { x++ }
	f()
	x += 1
	b[0] = byte(x)
}

func generic[T ~uint32 | ~uint16](b []byte, x T) {
	for i := range b {
		b[i] = byte(x)
		x >>= 8
		x++
	}
}

func rangeUint(b []byte, n uint32) {
	for i := range n {
		b[i] = byte(i)
	}
	for i := range uint32(200) {
		b[i] = byte(i)
	}
	for i := range uint32(300) {
		b[i] = byte(i)
	}
}

func mapOps(m map[string]uint32, b []byte) {
	m["a"]++
	m["b"] >>= 24
	b[0] = byte(m["a"])
	b[1] = byte(m["b"])
}

func useAll() {
	generic(nil, uint32(1))
	generic(nil, uint16(1))
}
