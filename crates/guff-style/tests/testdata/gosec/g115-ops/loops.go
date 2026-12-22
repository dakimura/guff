// Package g115ops converts variables that a compound assignment or an
// increment updates.
package g115ops

func shiftRangeInt(b []byte, x uint64) {
	for i := range 8 {
		b[i] = byte(x)
		x >>= 8
	}
}

func shiftFor(b []byte, x uint64) {
	for i := 0; i < len(b); i++ {
		b[i] = byte(x)
		x >>= 8
	}
}

func shiftRangeSlice(b []byte, x uint32) {
	for i := range b {
		b[i] = byte(x)
		x >>= 8
	}
}

func shiftByOne(b []byte, x uint64) {
	for i := range b {
		b[i] = byte(x)
		x >>= 1
	}
}

func shiftSigned(b []byte, x int) {
	for i := range b {
		b[i] = byte(x)
		x >>= 8
	}
}

func shiftByVar(b []byte, x uint64, n int) {
	for i := range b {
		b[i] = byte(x)
		x >>= n
	}
}

func shiftByConst(b []byte, x uint64) {
	const step = 8
	const typed uint8 = 8
	for i := range b {
		b[i] = byte(x)
		x >>= step
		x >>= typed
	}
}

func shiftSpelled(b []byte, x uint64) {
	for i := range b {
		b[i] = byte(x)
		x = x >> 8
	}
}

func shiftThenConvert(b []byte, x uint64) {
	for i := range b {
		x >>= 8
		b[i] = byte(x)
	}
}

func shiftAfterLoop(x uint64) byte {
	for range 3 {
		x >>= 8
	}
	return byte(x)
}

func shiftLeft(b []byte) {
	x := uint64(1)
	for i := range b {
		b[i] = byte(x)
		x <<= 1
	}
}

func shiftLeftParam(b []byte, x uint64) {
	for i := range b {
		b[i] = byte(x)
		x <<= 1
	}
}

func shiftNested(b [][]byte, x uint64) {
	for i := range b {
		for j := range b[i] {
			b[i][j] = byte(x)
			x >>= 8
		}
	}
}

func inc(b []byte, n int) {
	var pi uint16
	for i := 0; i < n; i++ {
		pi++
		b[0] = byte(pi >> 8)
		b[1] = byte(pi)
	}
}

func incWrapped(b []byte, n int) {
	var pi uint16
	for i := 0; i < n; i++ {
		pi++
		b[1] = byte(pi)
		if pi == 60000 {
			pi = 0
		}
	}
}

func incNeq(b []byte, n int) {
	var pi uint16
	for i := 0; i < n; i++ {
		pi++
		b[1] = byte(pi)
		if pi != 7 {
			b[0] = 1
		}
	}
}

func incFrom(b []byte, pi uint16) {
	for range b {
		pi++
		b[1] = byte(pi)
	}
}

func incFromLarge(b []byte) {
	pi := uint16(250)
	for range b {
		pi++
		b[1] = byte(pi)
	}
}

func dec(b []byte) {
	pi := uint16(100)
	for range b {
		pi--
		b[1] = byte(pi)
	}
}

func decSigned(b []byte) {
	pi := 100
	for range b {
		pi--
		b[1] = byte(pi)
	}
}

func incSigned(b []byte) {
	n := 0
	for range b {
		n++
		b[1] = byte(n)
		_ = uint32(n)
		_ = int32(n)
	}
}

type counter uint16

func incNamed(b []byte) {
	var c counter
	for range b {
		c++
		c += 2
		b[1] = byte(c)
	}
}
