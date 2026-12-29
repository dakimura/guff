// Package misc has the star, index, position and call-kind shapes.
package misc

import (
	"fmt"
	"io"
	"os"
)

func stars(f float64, a any, n namedInt, p *int, r rune, e fmt.Stringer) {
	fmt.Printf("%*d", "x", 1)
	fmt.Printf("%.*d", "x", 1)
	fmt.Printf("%*.*d", "x", "y", 1)
	fmt.Printf("%*.*d", "x", "y", "z")
	fmt.Printf("%*d %d", "x", 1, "z")
	fmt.Printf("%*d %*d", "x", 1, "z", 2)
	fmt.Printf("%*d %d", "x", 1)
	fmt.Printf("%*d", "x", 1, 2)
	fmt.Printf("%[1]*.[1]*d", "x", 1)
	fmt.Printf("%*d", f, 1)
	fmt.Printf("%*d", a, 1)
	fmt.Printf("%*d", e, 1)
	fmt.Printf("%*d", n, 1)
	fmt.Printf("%*d", p, 1)
	fmt.Printf("%*d", r, 1)
	fmt.Printf("%*d", nil, 1)
	fmt.Printf("%*d", uint8(1), 1)
	fmt.Printf("%*%", "x")
	fmt.Printf("%*%")
	fmt.Printf("%[0]*d", 1)
	fmt.Printf("%.[0]*d", 1)
	fmt.Printf("%[2]*d", 1, "x", 1)
	fmt.Printf("%[2]*[1]d", 1, "x")
	fmt.Printf("%[2]*[1]d", "y", "x", 1)
}

type namedInt int

// An explicit index: the type is that of the indexed operand, but the number
// and the type in the message are those of the running one.
func indices() {
	fmt.Printf("%[1]d", "x")
	fmt.Printf("%[2]d", 1, "x")
	fmt.Printf("%[2]d", "y", "x")
	fmt.Printf("%[2]d", true, "x")
	fmt.Printf("%[2]d %[1]d", 1, 2)
	fmt.Printf("%d %[1]s %d", 1, 2, 3)
	fmt.Printf("%[3]s %d", 1, 2, 3, 4)
	fmt.Printf("%[2]s %s", 1, "x", 3)
	fmt.Printf("%% %d", "x")
	fmt.Printf("%d %%", "x")
	fmt.Printf("%%", "x")
	fmt.Printf("%d %d", "x", "y")
	fmt.Printf("%d", "x", 1)
	fmt.Printf("%d %d", "x")
	fmt.Printf("%+d %-10.3d %#x % x", "x", 1, 2, 3)
	fmt.Printf("%-10.3d", "x")
}

func calls(w io.Writer) {
	defer fmt.Printf("%d", "x")
	go fmt.Printf("%d", "x")
	fmt.Fprintf(w, "%d", "x")
	fmt.Fprintf(os.Stderr, "%*d", "x", 1)
	_ = fmt.Errorf("%d", "x")
	_ = fmt.Sprintf(
		"%d",
		"x",
	)
	f := fmt.Sprintf
	_ = f("%d", "x")
	func() {
		_ = fmt.Sprintf("%d", "x")
	}()
	_ = fmt.Sprintf(("%d"), "x")
	_ = fmt.Appendf(nil, "%d", "x")
	fmt.Fscanf(nil, "%d", "x")
	format := "%d"
	_ = fmt.Sprintf(format, "x")
	type str string
	const c str = "%d"
	_ = fmt.Sprintf(string(c), "x")
	v := str("%d")
	_ = fmt.Sprintf(string(v), "x")
}

func branches(b bool) {
	format := "%d"
	if b {
		format = "%d"
	}
	_ = fmt.Sprintf(format, "x")
	if b {
		format = "%s"
	}
	_ = fmt.Sprintf(format, 1)
}

func loop[T any](xs []T) {
	for i, x := range xs {
		fmt.Printf("%s %d", i, x)
	}
}

var pkgVar = fmt.Sprintf("%d", "x")

var pkgFunc = func() string { return fmt.Sprintf("%d", "x") }

func init() {
	fmt.Printf("%d", "x")
	loop([]int{1})
}

type t struct{ s string }

func (v t) method() { fmt.Printf("%d %d", v, v.s) }

var _ = t.method

func dead() {
	return
	fmt.Printf("%d", "x")
}
