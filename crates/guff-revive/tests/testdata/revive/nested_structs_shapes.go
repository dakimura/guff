// Package shapes holds the field-type shapes revive's nested-structs walks
// into, and a select whose clauses function-length counts as one statement
// each.
package shapes

// Shapes nests struct types behind every kind of type expression.
type Shapes struct {
	// Reported: a struct behind a pointer, in a func signature (both
	// sides), behind an ellipsis, and a struct field of a struct field.
	P *struct{ X int }
	F func(struct{ X int }) struct {
		Y int
	}
	E func(...struct{})
	S struct {
		In struct{}
	}
	// An array of structs is reported at its `[`.
	A1 []struct {
		B int
	}
	A2 [2]struct{}
	// Not reported: the element is parenthesised or a pointer, or the
	// array's element is another array; maps and channels stop the walk.
	A3 [](struct{ X int })
	A4 []*struct{}
	A5 [][]struct{}
	M  map[string]struct{}
	Ch chan struct{}
}

// Generic is instantiated with a struct type argument.
type Generic[T any] struct{ v T }

// Inst reports the type argument.
type Inst struct {
	G Generic[struct{}]
}

// Select has six statements upstream: the switch and its two, the for, the
// select, and the comm clause — whose own body is not counted.
func Select(x int, ch chan int) {
	switch x {
	case 1:
		println()
		return
	}
	for {
		select {
		case <-ch:
			if x > 0 {
				x++
			}
		}
	}
}

// SelectTwo has two comm clauses, each one statement.
func SelectTwo(ch chan int) {
	select {
	case v := <-ch:
		println(v)
		println(v)
	default:
		println()
		println()
	}
}
