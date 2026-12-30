// Package critic holds expressions broken over lines, and expressions with a
// comment inside, where go-critic quotes them.
package critic

import (
	"database/sql"
	"os"
	"sort"
	"strings"
)

type node struct {
	next *node
	arr  [4]int
	n    int
}

func (p node) get(int) int { return p.n }

func underefs(p *node, pp **node, a *[4]int, aa **[4]int, sl *[]int) int {
	x := (*p).n
	x += (*p.
		next).n
	x += (*p).
		n
	x += (**pp).n
	x += (*a)[0]
	x += (*a)[x+
		1]
	x += (*(*aa))[2]
	x += (*sl)[0]
	x += (*p /* here */).n
	return x
}

func dups(a, b int, m map[string]int) {
	switch {
	case a ==
		b:
	case a > b:
	case a ==
		b:
	}
	switch a {
	case b +
		1:
	case b +
		1:
	}
	_ = map[int]int{
		a + b: 1,
		a +
			b: 2,
	}
}

func conds(x, y int, s string) {
	if x < 10 &&
		x > 20 {
		println()
	}
	if x == 1 && x ==
		2 {
		println()
	}
	for i := 0; i >
		10; i++ {
		println()
	}
	for i := 0; i > /* n */ 10; i++ {
		println()
	}
}

func weak(xs []int) bool {
	return xs != nil &&
		xs[0] != 0
}

func simplify(a, b, c int, s string, f float64) {
	_ = !(a <
		b)
	_ = !!(a ==
		b)
	_ = !(a == b) &&
		!(b >
			c)
	_ = a > b ||
		a == b
	_ = a >
		b-1
	_ = a+1 >
		b
	_ = a > 10 &&
		a < 12
	_ = a < 11 || a > 11
	_ = !(f < 1.5)
	_ = !(len(s) == 0) && !(a /* one */ < b)
	_ = func() bool {
		return !(a < b)
	}()
	_ = strings.Contains(s, "x") == !(a < b)
	_ = (!(a == 1)) == !(b == 1)
}

func order(v any) {
	switch v.(type) {
	case interface{ Error() string }:
	case *os.
		PathError:
	}
}

func nilVal(err *node, m map[string]*node) *node {
	if m["a"+
		"b"] == nil {
		return m["a"+
			"b"]
	}
	if err.
		next == nil {
		return err.
			next
	}
	return nil
}

func sorts(xs struct{ a, b []int }) {
	sort.Slice(xs.
		a, func(i, j int) bool { return xs.b[i] < xs.b[j] })
}

func queries(db struct{ *sql.DB }) {
	_, _ = db.
		DB.Query("UPDATE t SET a = 1")
}

type option func(*node)

func with(n int) option { return func(*node) {} }

func build(...option) {}

func options() {
	build(
		with(1+
			2),
		with(1+
			2),
	)
}

func exprs(n node) {
	_ = node.get(node{
		n: 1,
	}, 2)
	_ = *new(int)
}

func deferred() {
	defer func(a, b int) {
		println(a, b)
	}(1,
		2)
	os.Exit(1)
}

func deferredCall() {
	defer println(1,
		2) // c
	os.
		Exit(1)
}

type gen[T any] int

func floats(a, b float64, n int, ok bool, g func(bool) bool) {
	_ = ok && g(!(a < b))
	_ = ok && g(!(n < 1))
	_ = !(int(a*1.5) > n)
	_ = gen[int](n) > 1 || gen[int](n) == 1
	_ = int64(n) > 1 || int64(n) == 1
}

func received(ch chan error, f func() error, err error, m map[int]error) error {
	if f() == nil {
		return f()
	}
	if <-ch == nil {
		return <-ch
	}
	if err == (nil) {
		return err
	}
	if m[1] == nil {
		return m[1]
	}
	return nil
}

func loops(n int, xs []int, p *int, f float64) {
	for i := 0; i > n; i++ {
		println(i)
	}
	for i := 0; i > n; i++ {
		n--
	}
	for i := 0; i > n; i++ {
		i += 2
	}
	for i := 0; n < i; i++ {
		p = &n
	}
	for i := 0; i > len(xs); i++ {
		println(i)
	}
	for i := 0; i > *p; n++ {
		println(i)
	}
	for i := 0; i > xs[0]; i++ {
		xs[0] = 1
	}
	for i := 0; i > 10; i++ {
		{
			i := 1
			i++
		}
	}
	const lo, hi = 1, 2
	if n < lo && n > hi {
		println()
	}
	if f < 1.5 && f > 1+
		1.5 {
		println()
	}
	if n < 'a' && n > 98 {
		println()
	}
}

var atPackageLevel = func(n int) {
	for i := 0; i > n; i++ {
		println(n < 1 && n > 2)
	}
}
