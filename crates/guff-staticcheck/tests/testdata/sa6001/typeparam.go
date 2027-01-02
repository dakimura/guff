// Package typeparam looks converted keys up in maps whose type is a type
// parameter, and in maps with an interface key.
package typeparam

type NM map[string]int

func M1[P map[string]int](p P, k []byte) int {
	s := string(k)
	return p[s]
}

func M2[P ~map[string]int](p P, k []byte) int {
	s := string(k)
	return p[s]
}

func M3[P NM](p P, k []byte) int {
	s := string(k)
	return p[s]
}

func M4[P map[string]int | NM](p P, k []byte) int {
	s := string(k)
	return p[s]
}

func M6[P map[string]int](p P, k []byte) {
	s := string(k)
	p[s] = 1
}

func M7[P map[string]int](p P, k []byte) (int, bool) {
	s := string(k)
	v, ok := p[s]
	return v, ok
}

func M8[K comparable, V any, P ~map[string]V](p P, k []byte) V {
	s := string(k)
	return p[s]
}

func M9[P interface {
	~map[string]int
	Get()
}](p P, k []byte) int {
	s := string(k)
	return p[s]
}

func M10(p NM, k []byte) int {
	s := string(k)
	return p[s]
}

func M11[B []byte, P map[string]int](p P, k B) int {
	s := string(k)
	return p[s]
}

type T[P map[string]int] struct{ m P }

func (t T[Q]) Get(k []byte) int {
	s := string(k)
	return t.m[s]
}

func M12[P map[string]int](p P, k []byte) int {
	n := 0
	s := string(k)
	for range 3 {
		n += p[s]
	}
	return n
}

func M13[P []int](p P, k []byte) int {
	s := string(k)
	return p[len(s)]
}

func M14[P map[any]int](p P, k []byte) int {
	s := string(k)
	return p[s]
}

func M15(p map[any]int, k []byte) int {
	s := string(k)
	return p[s]
}
