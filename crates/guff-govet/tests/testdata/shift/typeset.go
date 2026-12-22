package shift

type narrow interface{ ~int8 | ~int16 }

type embedsNarrow interface {
	narrow
	comparable
}

type meet interface {
	~int8 | ~int32 | ~int64
	~int32 | ~int64 | ~uint8
}

type small uint8

type namedTerm interface{ small | uint32 }

type aliasTerm = interface{ ~uint16 | ~uint32 }

type wordy interface{ ~int | ~int64 }

type box[T narrow] struct {
	f T
	a [2]T
}

func single[T ~int8](x T) {
	_ = x << 7
	_ = x << 8 // want 8
}

func sameWidth[T ~int8 | ~uint8](x T) {
	_ = x >> 8 // want 8
}

func union[T ~int8 | ~int16](x T) {
	_ = x << 7
	_ = x << 10 // want may be 8
	x <<= 20    // want may be 8
	x >>= 8     // want may be 8
}

func embedded[T embedsNarrow](x T) {
	_ = x << 8 // want may be 8
}

func intersected[T meet](x T) {
	_ = x << 31
	_ = x << 32 // want may be 32
}

func namedInUnion[T namedTerm](x T) {
	_ = x << 9 // want may be 8
}

func aliased[T aliasTerm](x T) {
	_ = x << 15
	_ = x << 16 // want may be 16
}

func words[T wordy](x T) {
	_ = x << 63
	_ = x << 64 // want 64
}

func (b *box[T]) method(p *T, m map[string]T) {
	_ = b.f << 8 // want may be 8
	b.a[1] <<= 9 // want may be 8
	_ = *p >> 8  // want may be 8
	m["k"] <<= 8 // want may be 8
	_ = -b.f << 8 // want may be 8
}

func nested[T narrow, S ~[]T](s S) {
	_ = s[0] << 8 // want may be 8
	func() {
		for _, v := range s {
			_ = v << 8 // want may be 8
		}
	}()
	_ = int32(s[0]) << 31
	_ = int32(s[0]) << 32 // want 32
}

func counts(x int8, u uint8, s small, n uint) {
	const f = 8.0
	const c = 8 + 0i
	const r = '\b'
	_ = x << f        // want 8
	_ = x << 8.0      // want 8
	_ = x << 7.0
	_ = x << c        // want 8
	_ = x << r        // want 8
	x >>= f           // want 8
	_ = u << (1 << 3) // want 8
	_ = s << 8        // want 8
	_ = x << n
	_ = x << uint64(1<<62) // want 8
	_ = x << uint64(1<<63)
	_ = x << 18446744073709551615
	_ = 1 << 7 << n
	_ = x << 8 << 8 // want two
}
