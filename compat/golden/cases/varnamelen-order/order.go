package varnamelenorder

import "fmt"

// Upstream reports every variable before the first parameter, every parameter
// before the first named result, and type parameters last. Each line below has
// findings of two kinds; `uniq-by-line` keeps the one reported first.

// A variable and the parameter of the literal it holds.
func variableBeforeParameter() {
	fn := func(q int) {
		fmt.Println("a")
		fmt.Println("b")
		fmt.Println("c")
		fmt.Println("d")
		fmt.Println("e")
		fmt.Println("f")
		fmt.Println(q)
	}
	fn(1)
}

// The parameter is the earlier one in the source here.
func parameterEarlierInSource() {
	func(q int) { v := q + 1; fmt.Println(v)
		fmt.Println("a")
		fmt.Println("b")
		fmt.Println("c")
		fmt.Println("d")
		fmt.Println("e")
		fmt.Println("f")
		fmt.Println(q, v)
	}(1)
}

// A constant is reported with the variables.
func constantEarlierThanParameter() {
	func(q int) { const k = 3; fmt.Println(k)
		fmt.Println("a")
		fmt.Println("b")
		fmt.Println("c")
		fmt.Println("d")
		fmt.Println("e")
		fmt.Println("f")
		fmt.Println(q, k)
	}(1)
}

func parameterBeforeResult(q int) (r int) {
	fmt.Println("a")
	fmt.Println("b")
	fmt.Println("c")
	fmt.Println("d")
	fmt.Println("e")
	fmt.Println("f")
	r = q
	return r
}

type box struct{ n int }

// A receiver is a parameter: before the result.
func (z box) receiverBeforeResult() (r int) {
	fmt.Println("a")
	fmt.Println("b")
	fmt.Println("c")
	fmt.Println("d")
	fmt.Println("e")
	fmt.Println("f")
	r = z.n
	return r
}

// The type parameter is written first and reported last.
func typeParameterLast[T any](q int) {
	fmt.Println("a")
	fmt.Println("b")
	fmt.Println("c")
	fmt.Println("d")
	fmt.Println("e")
	fmt.Println("f")
	var held T
	fmt.Println(q, held)
}

func resultBeforeTypeParameter[T any]() (r int) {
	fmt.Println("a")
	fmt.Println("b")
	fmt.Println("c")
	fmt.Println("d")
	fmt.Println("e")
	fmt.Println("f")
	var held T
	fmt.Println(held)
	r = 1
	return r
}
