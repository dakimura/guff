package shapes

import "fmt"

// Shapes ultraware/whitespace v0.2.0's own testdata does not reach. Every
// BlockStmt is visited, not only function and if bodies.

func elseBlocks(a bool) {
	if a {
		fmt.Println("a")
	} else if !a {

		fmt.Println("else if")
	} else {
		fmt.Println("else")

	}
}

func loops(xs []int, ch chan int) {
	for i := 0; i < 3; i++ {

		fmt.Println(i)
	}
	for _, x := range xs {
		fmt.Println(x)

	}
	for {

		break
	}
	select {

	case v := <-ch:

		fmt.Println(v)
	default:
	}
}

func switches(x int) {
	switch x {

	case 1:

		fmt.Println("one")

	case 2:
		fmt.Println("two")

	}
	switch y := any(x).(type) {
	case int:
		_ = y

	}
}

func bareBlocks() {
	{

		fmt.Println("bare")
	}
label:
	{
		fmt.Println("labeled")

	}
	goto label
}

func emptyBlocks() {
	if true {

	}
	for {


	}
}

func deferAndGo() {
	defer func() {

		fmt.Println("defer")
	}()
	go func() {
		fmt.Println("go")

	}()
}

func openingComments() {
	if true { // same-line comment, then a blank line

		fmt.Println("x")
	}
	if true { /* a */ /* b */

		fmt.Println("x")
	}
	if true { // a
		// b

		fmt.Println("x")
	}
	if true { fmt.Println("same line") // c

		fmt.Println("x")
	}
}

func closingComments() {
	if true {
		fmt.Println("x") // trailing on the last statement

	}
	if true {
		fmt.Println("x")

		// before the closing brace
	}
	if true {
		fmt.Println("x")

	/* on the closing line */ }
	if true {
		fmt.Println("x")
		/* spans
		lines */

	}
}

func singleLine() { fmt.Println("x") } // after a single-line body

func multiIfShapes(a, b bool) {
	if x := a; x &&
		b {
		fmt.Println("init and multi-line cond")
	}
	if x := fmt.Sprint(
		a,
	); x != "" {
		fmt.Println("multi-line init, single-line cond")
	}
	if a &&
		b {

		fmt.Println("multi-line cond with a blank line")
	}
	if a &&
		b {
	}
	if a &&
		b {
		/* a block comment does not count */
		fmt.Println("x")
	}
	if a {
		fmt.Println("x")
	} else if a &&
		b {
		fmt.Println("multi-line else-if")
	}
}

func typeParams[
	T any,
](x T) {
	fmt.Println(x)
}

func multiResults() (
	n int,
) {
	return 0
}

func multiResultsBlank() (
	n int,
) {

	return 0
}

type recv struct{}

func (r *recv) method(
	a int,
) {
	fmt.Println(a)
}

func (
	r *recv,
) recvOnly() {
	fmt.Println(r)
}

func funcLitShapes() {
	f := func(a int,
	) int {
		return a
	}
	_ = f
	g := func() (
		n int,
	) {

		return 0
	}
	_ = g
	_ = func(a int) int { return a }
}

func trailingAfterNested(a bool) {
	if a {
		if a {
			fmt.Println("x")

		}

	}

}
