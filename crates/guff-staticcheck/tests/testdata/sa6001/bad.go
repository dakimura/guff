package main

func f(m map[string]int, b []byte) {
	k := string(b)
	_ = m[k]
	_ = m[k]
}

// One lookup is enough: upstream has no count threshold, only the requirement
// that every referrer of the conversion is a map read.
func one(m map[string]int, b []byte) int {
	k := string(b)
	return m[k]
}

// A type parameter with a byte slice among its terms: the conversion is a
// MultiConvert (a mix of cases) or a Convert, and upstream asks whether any
// term of the source's type set is a byte slice.
func mixed[T ~string | ~[]byte](m map[string]int, b T) int {
	k := string(b)
	return m[k]
}

func onlyBytes[T ~[]byte](m map[string]int, b T) int {
	k := string(b)
	return m[k]
}

type Bytes []byte

func named(m map[string]int, b Bytes) int {
	k := string(b)
	return m[k]
}

// A named element declared as `byte` has the predeclared `byte` as its
// underlying type.
type By byte

func namedByte(m map[string]int, b []By) int {
	k := string(b)
	return m[k]
}
