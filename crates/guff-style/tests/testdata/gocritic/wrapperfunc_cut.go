// wrapperFunc's two `strings.Cut` rules: a statement-list pattern with `$*_`
// gaps, and an `if` with no `else`. gogrep tries every `$*_` with the fewest
// statements first, resumes after a match, and compares repeated captures
// structurally (`(s)[:i]` is not `s[:i]`). Measured against golangci-lint
// 2.16.0; the golden case gocritic-wrapperfunc pins the result.
package wrapperfunc

import (
	"fmt"
	str "strings"
	"strings"
)

func cutShapes(s string) (string, string) {
	var x, y string
	i := strings.Index(s, "=")
	x, y = s[:i], s[i+1:]
	return x, y
}

func cutShapes2(s string) (x, y string) {
	if i := strings.Index(s, "="); i != -1 {
		x, y = s[:i], s[i+1:]
	}
	return
}

type pair struct{ a, b string }

func cutMore(s, t string, ch chan int, p *pair) (x, y string) {
	i := strings.Index(s, "=")
	fmt.Println(i)
	x, y = s[:i], s[i+1:]

	j := strings.Index(t, ":")
	x = t[:j]
	fmt.Println(x)
	y = t[j+1:]

	k := strings.Index(s, ",")
	y = s[k+1:]
	x = s[:k]

	a := strings.Index(s, "a")
	b := strings.Index(s, "b")
	x, y = s[:b], s[b+1:]
	_ = a

	c := strings.Index(s, "c")
	x, y = t[:c], s[c+1:]
	x, y = s[:c], s[c+2:]
	x, y = s[:c], s[c+0x1:]

	d := str.Index(p.a, "d")
	p.b, y = p.a[:d], p.a[d+1:]

	e := strings.Index(s, "e")
	x2, y2 := s[:e], s[e+1:]
	_, _ = x2, y2

	f := strings.Index(s, "f")
	x, y = s[:f], s[f+1:]
	x, y = s[:f], s[f+1:]

	switch {
	case len(s) > 0:
		m := strings.Index(s, "m")
		x, y = s[:m], s[m+1:]
	}
	select {
	case <-ch:
		n := strings.Index(s, "n")
		x, y = s[:n], s[n+1:]
	default:
	}
	for range 3 {
		o := strings.Index(s, "o")
		x, y = (s)[:o], s[o+1:]
		q := strings.Index(s, "q")
		_, y = s[:q], s[q+1:]
	}
	func() {
		r := strings.Index(s, "r")
		x, y = s[:r], s[r+1:]
	}()
	long := strings.Index(s+"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "=")
	x, y = (s+"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")[:long], s[long+1:]
	return
}

func cutIf(s string) (x, y string) {
	if i := strings.Index(s, "="); i >= 0 {
		x, y = s[:i], s[i+1:]
	}
	if i := strings.Index(s, "="); i != -1 {
		fmt.Println(i)
		x = s[:i]
		fmt.Println(x)
		y = s[i+1:]
		fmt.Println(y)
	}
	if i := strings.Index(s, "="); i >= 0 {
		x = s[:i]
		y = s[i+1:]
	} else {
		x = s
	}
	if i := strings.Index(s, "="); i > -1 {
		x, y = s[:i], s[i+1:]
	}
	if i := strings.Index(s, "="); i != -1 {
		{
			x, y = s[:i], s[i+1:]
		}
	}
	if i := strings.Index(s, "="); -1 != i {
		x, y = s[:i], s[i+1:]
	}
	if j := strings.Index(s, "="); j != - 1 {
		y = s[j+1:]
		x = s[:j]
		x = s[:j]
		y = s[j+1:]
	}
	if i := strings.IndexByte(s, '='); i >= 0 {
		x, y = s[:i], s[i+1:]
	}
	if i := strings.Index(s, "="); i >= 0 {
		x, y = s[:i], s[i+1:]
		x, y = s[:i], s[i+1:]
	}
	return
}

func cutLong(s string) (x, y string) {
	l := strings.Index(strings.TrimSpace(s+"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"), "=")
	x, y = strings.TrimSpace(s+"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")[:l], strings.TrimSpace(s+"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")[l+1:]
	return
}
