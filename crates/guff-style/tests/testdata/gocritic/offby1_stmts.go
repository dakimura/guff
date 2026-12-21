// offBy1's statement-pair rules: `$i := strings.Index($s, $_)` (or
// `bytes.Index`) immediately followed by `$_ := $slicing[$i:]` / `[:$i]`, with
// `:=` or `=`, where the slice operand is the same source text as `$s`.
// Measured against golangci-lint 2.16.0; the golden case gocritic-wrapperfunc
// pins the result.
package wrapperfunc

import (
	"bytes"
	"fmt"
	str "strings"
	"strings"
)

type rec struct{ name string }

func offBy1Shapes(s, t string, b []byte, r *rec) {
	i := strings.Index(s, "=")
	v := s[i:]
	j := strings.Index(s, "=")
	v = s[:j]
	k := bytes.Index(b, []byte("="))
	w := b[k:]
	l := bytes.Index(b, []byte("="))
	w = b[:l]
	m := str.Index(s, "=")
	v = s[m:]
	n := strings.Index(r.name, "=")
	v = r.name[:n]
	o := strings.Index(s, "=")
	v = (s)[:o]
	p := strings.Index(s, "=")
	v = t[:p]
	q := strings.Index(s, "=")
	fmt.Println(q)
	v = s[:q]
	x := strings.Index(s, "=")
	v = s[x+1:]
	y := strings.Index(s, "=")
	v = s[y:len(s)]
	z := strings.Index(s, "=")
	_ = s[:z]
	a := strings.Index(s , "=")
	v = s[:a]
	c := strings.LastIndex(s, "=")
	v = s[:c]
	d := strings.Index(s+"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "=")
	v = s+"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"[:d]
	e := strings.Index(s, "=")
	v, w = s[:e], b
	f := strings.Index(s, "=")
	v = s[:f]
	g := strings.Index(s, "=")
	v = s[:g]
	switch {
	case true:
		h := strings.Index(s, "=")
		v = s[h:]
	}
	_, _ = v, w
}

func offBy1Long(s string) string {
	d := strings.Index(strings.TrimSpace(s+"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"), "=")
	v := strings.TrimSpace(s+"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")[d:]
	return v
}
