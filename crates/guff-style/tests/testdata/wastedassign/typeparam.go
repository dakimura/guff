//go:build go1.23

// Package typeparam holds stores around values of type-parameter type. go/ssa
// treats such a value like the terms of its constraint (the core type). When
// guff-ssa left the code out, the reads in there went missing and the stores
// before them looked wasted; the stores in there were not looked at.
package typeparam

func use(...any) {}

func cond() bool { return true }

func num() int { return 1 }

// PartitionBy is samber/lo's: seen is read in the body.
func PartitionBy[T any, K comparable, Slice ~[]T](collection Slice, iteratee func(item T) K) []Slice {
	result := []Slice{}
	seen := map[K]int{}

	for i := range collection {
		key := iteratee(collection[i])

		resultIndex, ok := seen[key]
		if !ok {
			resultIndex = len(result)
			seen[key] = resultIndex
			result = append(result, Slice{})
		}

		result[resultIndex] = append(result[resultIndex], collection[i])
	}

	return result
}

func overSlice[S ~[]int](s S) {
	x := 1
	y := num() // want
	for i, v := range s {
		use(x, i, v)
		y = 2 // want
		y = 3
		use(y)
	}
}

func overArray[A ~[3]int](a A) {
	x := 1
	for i, v := range a {
		use(x, i, v)
		x = 2 // want
		x = 3
	}
}

func overPointer[P ~*[3]int](p P) {
	x := 1
	for i, v := range p {
		use(x, i, v)
		x = 2 // want
		x = 3
	}
}

func overMap[M ~map[string]int](m M) {
	x := 1
	for k, v := range m {
		use(x, k, v)
		x = 2 // want
		x = 3
	}
}

func overString[S ~string](s S) {
	x := 1
	for i, r := range s {
		use(x, i, r)
		x = 2 // want
		x = 3
	}
}

func overInt[N ~int64](n N) {
	x := 1
	for i := range n {
		use(x, i)
		x = 2 // want
		x = 3
	}
}

func overChan[C ~chan int](c C) {
	x := 1
	for v := range c {
		use(x, v)
		x = 2 // want
		x = 3
	}
}

// The core type of channels that differ in direction is the directional one.
func overChans[C ~chan int | ~<-chan int](c C) {
	x := 1
	for v := range c {
		use(x, v)
		x = 2 // want
		x = 3
	}
}

func overFunc[F ~func(func(int) bool)](f F) {
	x := 1
	for v := range f {
		y := x // want
		y = v  // want
		y = 2
		use(y)
	}
}

func overFuncYield[Y ~func(int) bool](f func(Y)) {
	for v := range f {
		y := v // want
		y = 2
		use(y)
	}
}

// Assigned, not declared, and left early: no path leads back to the loop.
func assigned[S ~[]int](s S) {
	x := 0
	for x = range s { // want
		return
	}
	use(x)
}

func labelled[S ~[]int](s S) {
	x := 1
L:
	for range s {
		for cond() {
			if cond() {
				x = 2
				continue L
			}
			x = 3
			break L
		}
		x = 4
	}
	x++ // want
	x = 5
	use(x)
}

func makeSlice[S ~[]int]() S {
	n := num()
	c := 1 // want
	if c = 2; cond() {
		n = 3
	}
	return make(S, n, n+c)
}

func makeMap[M ~map[int]int]() M {
	n := num() // want
	n = 3
	return make(M, n)
}

func makeChan[C ~chan int]() C {
	n := num() // want
	n = 3
	return make(C, n)
}

// Slicing an array takes its address: it moves to the heap, and the stores to
// it are not reported.
func sliceArray[A ~[3]int]() {
	var a A
	a = A{1}
	a = A{2}
	use(a[:])
}

func copyArray[A ~[3]int]() {
	var a A
	a = A{1} // want
	a = A{2}
	use(a)
}

func send[C ~chan any](c C) {
	x := num() // want
	x = 2
	c <- x
	select {
	case c <- x:
		x = 3 // want
	default:
	}
}

func call[F ~func(any, ...any)](f F) {
	x := num() // want
	x = 2
	f(x, x)
	x = 3 // want
}
