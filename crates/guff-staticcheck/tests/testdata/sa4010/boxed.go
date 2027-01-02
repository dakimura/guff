// An append passed to another append as an element is used: go/ir converts it to
// the element type and stores it into the array of the variadic parameter. As
// the slice appended to, or spread, it is only used if the outer append is.
package boxed

type named []int

type sized interface{ Len() int }

type lenner []int

func (l lenner) Len() int { return len(l) }

func boxedElem(n int) {
	var v []any
	v = append(v, append([]any{}, n))
}

func boxedInts(n int) {
	var v []any
	v = append(v, 1, append([]int{}, n))
}

func boxedMethods(n int) {
	var v []sized
	v = append(v, append(lenner{}, n))
}

func changedType(n int) {
	var v []named
	v = append(v, append([]int{}, n))
}

func sameType(n int) {
	var v [][]int
	v = append(v, append([]int{}, n))
}

func spread(n int) {
	var v []any
	v = append(v, append([]any{}, n)...)
}

func panics(n int) {
	var v []int
	v = append(v, n)
	panic(v)
}

func deletes(m map[any]int, n int) {
	var v []int
	v = append(v, n)
	delete(m, &v)
}

type tree []tree

func ownElement() {
	x := make(tree, 0)
	x = append(x, x) // stored into the variadic array, which may retain it
}

func ownBoxed() {
	x := make([]any, 0)
	x = append(x, x)
}

func ownSpread() {
	x := make(tree, 0)
	x = append(x, x...)
}

func otherElement() {
	x := make(tree, 0)
	y := make(tree, 0)
	x = append(x, y)
}
