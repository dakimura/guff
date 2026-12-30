// Package forbid breaks forbidden selectors over lines.
package forbid

import (
	"fmt"
	"strings"
)

type box struct{ p *strings.Builder }

func calls(b *box, bs []box, m map[string]*box, f func(int, int) *box) {
	fmt.Println()
	fmt.
		Println()
	fmt. // c
		Println()
	b.p.String()
	b.
		p.String()
	(*b).p.String()
	(*b.p).String()
	bs[0].p.String()
	bs[1+
		2].p.String()
	m["a"].p.String()
	f(1,
		2).p.String()
	f(1 /* c */, 2).p.String()
	(b).p.String()
	func() *box { return b }().p.String()
	b.p.String /* c */ ()
	(b.p.String)()
	m["a"+"b"].p.String()
}

// labels are names like any other, and so is the last part of a selector whose
// left side is not a name.
func labels() {
StringLabel:
	for {
		for {
			break StringLabel
		}
		continue StringLabel
	}
}
