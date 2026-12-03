package main

func f(m map[string]int, b []byte) { _ = m[string(b)] }

// A map *write* is an `ir.MapUpdate`, not an `ir.MapLookup`, so it lands on
// upstream's `default:` arm and abandons the conversion. gitea writes
// `attributesMap[filename] = attribute2info` beside its read.
func write(m map[string]int, b []byte) int {
	k := string(b)
	v := m[k]
	m[k] = v + 1
	return v
}

// So does any other use of the key — argo-cd interpolates its into an error
// message next to the lookup.
func otherUse(m map[string]int, b []byte) (int, string) {
	k := string(b)
	v := m[k]
	return v, k
}

// `m[k]++` reads and writes.
func incdec(m map[string]int, b []byte) {
	k := string(b)
	m[k]++
}

// No term of the source's type set is a byte slice: a string type parameter,
// a rune slice and an unconstrained type parameter (no terms at all).
func onlyString[T ~string](m map[string]int, b T) int {
	k := string(b)
	return m[k]
}

func runes[T ~[]rune | ~string](m map[string]int, b T) int {
	k := string(b)
	return m[k]
}

// Upstream compares the element's underlying type with the predeclared
// `byte` by identity, and `uint8` is a different object: `[]uint8`, a named
// `uint8` element and a `~[]uint8` term are not reported.
func uint8s(m map[string]int, b []uint8) int {
	k := string(b)
	return m[k]
}

type U8 uint8

func namedUint8(m map[string]int, b []U8) int {
	k := string(b)
	return m[k]
}

func uint8Term[T ~[]uint8 | ~string](m map[string]int, b T) int {
	k := string(b)
	return m[k]
}
