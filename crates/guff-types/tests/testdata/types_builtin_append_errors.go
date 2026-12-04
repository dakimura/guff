package p

type B byte
type MyString string

func notByteElem(b []B, s string)                         { _ = append(b, s...) }
func otherTerm[T ~[]byte | ~string | ~[]int](b []byte, s T) { _ = append(b, s...) }
func namedElemSpread(b []byte, s []B)                     { _ = append(b, s...) }
func intFirst[T ~[]byte | ~string](b []int, s T)          { _ = append(b, s...) }
func tooMany(b []byte, s string)                          { _ = append(b, s, s...) }
func notSpread(b []byte, s string)                        { _ = append(b, s) }
func untypedNil(b []byte)                                 { _ = append(b, nil...) }
func runeSpread(b []byte, r []rune)                       { _ = append(b, r...) }

func variadic(xs ...int)    {}
func fixed(a, b int)        {}
func callCounts(s []int) {
	variadic(1, s...)
	fixed(1)
	fixed(1, 2, 3)
	fixed(s...)
	variadic()
	fixed(1, "a", 2.5, nil)
}
func two() ([]byte, string) { return nil, "" }
func ints() ([]int, []int)  { return nil, nil }
func vf(xs ...[]int)        {}
func nf(a, b []int)         {}

func multiValued() {
	_ = append(two()...)
	_ = append(ints()...)
	vf(ints()...)
	nf(ints()...)
	_ = append(two())
}
