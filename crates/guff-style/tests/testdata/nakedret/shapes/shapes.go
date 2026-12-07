package x

// Shapes nakedret v2.0.6's own testdata does not reach.

// A doc comment is not part of the length: FuncDecl.Pos() is the `func`
// keyword.
func docCommented() (n int) {
	n = 1
	return
}

// A signature spread over several lines counts from `func` to the closing
// brace of the body.
func multiLineSig(
	a int,
	b int,
) (
	sum int,
) {
	sum = a + b
	return
}

type T struct{}

// Methods are named by the method name alone.
func (T) method() (n int) {
	n = 2
	return
}

type G[E any] struct{ e E }

// A generic receiver does not change the name.
func (g *G[E]) Get() (e E) {
	e = g.e
	return
}

// Generic functions: type parameters are not part of the name.
func Generic[K comparable, V any](m map[K]V) (keys []K) {
	for k := range m {
		keys = append(keys, k)
	}
	return
}

// Blank result names still count as named results; the fix spells `_`.
func blankResult() (_ int, err error) {
	err = nil
	return
}

// A grouped result field contributes each name.
func grouped() (a, b int, c string) {
	a, b, c = 1, 2, "c"
	return
}

// An unnamed-result literal inside a named-result function: the naked return
// belongs to the literal, which has nothing to report.
func outerNamed() (err error) {
	f := func() {
		if err != nil {
			return
		}
		err = nil
	}
	f()
	return
}

// The reverse: a named-result literal inside an unnamed-result function.
func outerUnnamed() int {
	f := func() (n int) {
		n = 3
		return
	}
	return f()
}

// A naked return in a function without results at all.
func noResults() {
	if true {
		return
	}
}

// A literal declared on the same line as its enclosing literal.
func sameLine() (err error) {
	_ = func() (a int) { _ = func() (b int) { return }; return }
	return
}

// Literals as arguments and in composite literals.
func inArgs() (err error) {
	call(func() (n int) {
		return
	}, func() (m int) {
		m = 1
		return
	})
	_ = []func() (int, error){
		func() (n int, err error) {
			return
		},
	}
	return
}

func call(fs ...func() int) {}

// Inside select / switch / for / labeled blocks.
func controlFlow(ch chan int) (v int, ok bool) {
outer:
	for {
		select {
		case v, ok = <-ch:
			if !ok {
				return
			}
			break outer
		default:
			return
		}
	}
	switch x := any(v).(type) {
	case int:
		_ = x
		return
	}
	{
		return
	}
}

// Exactly 1, 5 and 30 lines: the boundary is `length > max`.
func oneLine() (n int) { return }

func fiveLines() (n int) {
	n = 1
	n = 2
	n = 3
	return
}

func thirtyLines() (n int) {
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	return
}

func thirtyOneLines() (n int) {
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	n++
	return
}

// A literal inside a method value expression and a struct field initializer.
var table = struct {
	f func() (n int)
}{
	f: func() (n int) {
		return
	},
}

// Naked returns in an init function and a function returning a func with
// named results (the inner func type's names are not the outer's).
func init() {
	return
}

func returnsFunc() (f func() (x int)) {
	return
}

// Result names on separate lines: the fix is printed by go/printer from the
// signature's idents, which keep their positions.
func multiLineResults() (
	a int,
	b int,
) {
	a, b = 1, 2
	return
}

func multiLineGrouped() (a,
	b int, c string) {
	return
}

// A blank line between names survives (go/printer keeps up to one), and
// names sharing a line stay `, `-separated after a break.
func blankLineBetween() (a int,

	b int) {
	a = 1
	b = 2
	n := a + b
	_ = n
	return
}

func manyLines() (
	a, b int,
	c string,


	d error,
) {
	a, b, c, d = 1, 2, "", nil
	return
}
