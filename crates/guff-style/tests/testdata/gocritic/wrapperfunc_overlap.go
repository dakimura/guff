// Two wrapperFunc strings.Cut matches whose statement ranges overlap: the
// first runs from `g :=` to `y = s[g+1:]`, the second from `h :=` to the last
// line. golangci-lint drops every gocritic fix in a file when two of them
// overlap, so this shape lives apart from wrapperfunc_cut.go, whose fixes the
// fix tier then compares one by one.
package wrapperfunc

import "strings"

func cutOverlap(s string) (x, y string) {
	g := strings.Index(s, "g")
	x = s[:g]
	h := strings.Index(s, "h")
	y = s[g+1:]
	x, y = s[:h], s[h+1:]
	return
}
