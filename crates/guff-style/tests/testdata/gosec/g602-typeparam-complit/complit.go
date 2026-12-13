// Package complit indexes composite literals whose type is a type parameter.
// go/ssa builds `T{...}` through the core type of T (a slicelit array
// resliced to T, or stores into a T allocation), so gosec G602 sees the
// literal's length and govet nilness sees a non-nil slice.
package complit

var sink any

func SlicePos[T ~[]int]() int {
	s := T{1, 2}
	return s[0] + s[1] + s[2]
}

func SliceKeyed[T ~[]int]() int {
	s := T{3: 1}
	return s[3] + s[4]
}

func SliceEmpty[T ~[]int]() int {
	s := T{}
	return s[0]
}

func SliceStr[T ~[]string]() string {
	s := T{"a", "b", 4: "c"}
	return s[4] + s[5]
}

type Ints []int

func SliceNamed[T Ints]() int {
	s := T{1}
	return s[0] + s[1]
}

func SliceInRange[T ~[]int]() int {
	s := T{1, 2, 3}
	return s[2]
}

func Nested[T ~[]int]() int {
	ss := []T{{1}, {1, 2}}
	return ss[0][0] + ss[1][1]
}

func Addr[T ~[]int]() int {
	p := &T{1, 2}
	sink = p
	return (*p)[1]
}

func Array[T ~[3]int](g func() int) T {
	ar := T{g()}
	ar = T{1, 2, 3}
	return ar
}

func Map[T ~map[int]*int]() int {
	m := T{1: nil}
	p := m[1]
	if p == nil {
		return 0
	}
	return *p
}

func Struct[T ~struct{ a, b []int }]() int {
	v := T{a: []int{1}}
	sink = v
	return 0
}

type PS struct{ a int }

// The elided `{…}` of a literal whose element or key type is a type
// parameter with a pointer core type is `&PS{…}`, not a nil P.
func PtrElem[P ~*PS]() int {
	xs := []P{{a: 1}}
	return (*PS)(xs[0]).a
}

func PtrKey[P ~*PS]() int {
	m := map[P]int{{a: 2}: 1}
	for k := range m {
		return (*PS)(k).a
	}
	return 0
}

func PtrSlice[P ~*[]int]() int {
	xs := []P{{1, 2}}
	return (*xs[0])[3]
}
