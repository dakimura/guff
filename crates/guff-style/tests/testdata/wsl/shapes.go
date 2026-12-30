package wsl

import "fmt"

type closer interface {
	Close() error
	Lock()
	Unlock()
}

type pair struct {
	f func()
	n int
}

func LeadingSameLine() { // on the brace's line
	fmt.Println(1)
}

func LeadingSameLineThenBlank() { // on the brace's line

	fmt.Println(1)
}

func LeadingNextLine() {
	// attached
	fmt.Println(1)
}

func LeadingBlankAfterComment() {
	// detached

	fmt.Println(1)
}

func LeadingBlankBeforeComment() {

	// attached
	fmt.Println(1)
}

func LeadingBlanksAround() {

	// alone

	fmt.Println(1)
}

func LeadingTwoGroups() { // on the brace's line
	// one

	// two

	/* three */
	fmt.Println(1)
}

func LeadingInline() {

	/* a */ fmt.Println(1)
}

func LeadingInlineTight() {

	/* a */fmt.Println(1)
}

func LeadingMultiLine() {
	/*
		text
	*/

	fmt.Println(1)
}

func TrailingAttached() {
	fmt.Println(1)
	// attached
}

func TrailingDetached() {
	fmt.Println(1)

	// detached
}

func TrailingSameLine() {
	fmt.Println(1) // same line

}

func TrailingSeveral() {
	fmt.Println(1) // same line
	// next line

	// one

	// two

}

func TrailingLeaf() {
	for {
		break
		// attached

		// detached
	}
	for {
		break

		// detached
	}

	return
	// after a bare return
}

func ExampleTrailing() {
	fmt.Println(1)

	// Output:
	// 1
}

func ExampleLeading() {

	fmt.Println(1)

	// Output: 1
}

func Empty() {

	// only a comment

}

func OneLine() { fmt.Println(1) }

func NestedExample() {
	func() {
		fmt.Println(1)

		// not an example's body
	}()
}

func Clauses(n int, v any, ch chan int) {
	switch n {

	case 0:

		fmt.Println(0)
	case 1: // on the colon's line

		fmt.Println(1)
	case 2:
		// attached
		fmt.Println(2)

	case 3:
		// detached

		fmt.Println(3)
		// trailing
	case 4:

		/* tight */fmt.Println(4)
		fmt.Println(4)
		fmt.Println(4)
		// trailing

		// trailing too
	default:
		fmt.Println(5)

	}

	switch v.(type) {
	case int:

		fmt.Println(0)
		// attached
	}

	select {
	case <-ch:

		fmt.Println(0)
	case ch <- 1:
		// detached

		fmt.Println(1)
		fmt.Println(1)
		fmt.Println(1)
	default:
	}
}

func Literals(run func(...func()) func()) func() {
	defer run(func() {

		fmt.Println("argument of a defer")
	})()

	go run(func() {

		fmt.Println("argument of a go")
	})()

	run(func() {}, func() {

		fmt.Println("argument of a call")
	})

	f := run(func() {

		fmt.Println("argument in an assignment")
	})

	p := pair{f: func() {

		fmt.Println("not looked at: in a composite literal")
	}}

	var g = func() {

		fmt.Println("not looked at: in a declaration")
	}

	{

		fmt.Println("a bare block")
	}

	if p.n == 0 {
		f()
	} else if p.n == 1 {

		g()
	} else {

		p.f()
	}

L:
	for {

		fmt.Println("not looked at: under a label")

		break L
	}

	return run(func() {

		fmt.Println("argument in a return")
	})
}

func Cuddles(c closer, a, b int, s []int, m map[string]int, ch chan int, v any) (err error) {
	x := a
	y := b
	for {
		fmt.Println(x, y)
		break
	}
	x = a
	switch {
	case x > 0:
	}

	x = a
	switch y {
	case 0:
	}

	x = a
	y = b
	switch y {
	case 0:
	}

	x = a
	switch v.(type) {
	case int:
		fmt.Println(x)
	}

	x = a
	switch v.(type) {
	case int:
		fmt.Println(y)
	}

	x = a
	y = b
	switch t := v.(type) {
	case int:
		fmt.Println(t, y)
	}

	x = a
	go c.Close()

	c.Lock()
	go c.Close()

	x = a
	go func() {
		fmt.Println(1)
		fmt.Println(x)
	}()

	x = a
	y = b
	go fmt.Println(y)
	go fmt.Println(x)

	x = a
	defer c.Close()

	_ = c.Close()
	fmt.Println(x)
	defer c.Close()

	_ = c.Close()
	fmt.Println(x)
	defer c.Close()
	fmt.Println(x)

	x = a
	ch <- x
	ch <- y
	x = <-ch
	select {
	case <-ch:
	}
	fmt.Println(m["a"])
	s = append(s, x)
	y = b
	s = append(s, append(s, 1)...)
	s = append(s[:1], y)

	switch v.(type) {
	}
	fmt.Println(x)

	for i := range s {
		fmt.Println(i)
	}
	fmt.Println(x)
	var z int
	fmt.Println(z)
	x++
	var w = x
	w++
	const k = 1
	x = k

	err = c.Close()

	if err != nil {
		return err
	}

	err = c.Close()
	// between
	if err != nil {
		return err
	}

	if err = c.Close(); err != nil {
		fmt.Println(x)
	}
	if err := c.Close(); err != nil {
		fmt.Println(err)
	}

	q := 1 // trailing
	// own line
	x = q
	// before a short declaration
	r := 2

	for _, i := range s {
		if i == 0 {
			continue
		}
		if r > 0 {
			fmt.Println(r)
			fmt.Println(r)
			continue
		}
	}
	return fmt.Errorf(
		"%d", x,
	)
}

func Multiline(f func(...int) int, use func(...any)) {
	x := f(
		1,
	)
	if x > 0 {
		use(x)
	}

	use(
		x,
	)
	if x > 0 {
		use(x)
	}

	y := f(
		1,
	)
	use(x)

	use(
		y,
	)
	x = y
	var (
		z = 1
	)
	use(z)

	if x > 0 {
		if y > 0 {
			use(z)
		}
	}
	z = 2
	for i := 0; i < 1; i++ {
		use(i)
		use(z)
	}

	z = 3
	for {
		use(1)
		use(z)
		break
	}
	goto end
end:
}
