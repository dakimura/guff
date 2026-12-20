package godox

import "fmt"

// TODO: a line comment at the left margin.
// FIXME a second keyword in the same group
// BUG
// bug: lower case, still a keyword
// TODOS is a different word, and so is BUGGY.
// todo(owner): parenthesised

/* A block comment whose keyword is not on its first line.

   TODO: reported at the slash, not on this line.
   FIXME: and again, at the same slash.
*/

/*TODO squeezed against the opener*/

const raw = `
// TODO: inside a raw string, not a comment
/* FIXME: nor this */
`

const quoted = "// TODO: inside a string" // BUG: but this trailing one counts

var r = '/' /* FIXME: after a rune */

func f(x int) int {
	// TODO: indented, inside a body
	y := x + /* BUG: inside an expression */ 1
	if y > 0 { // FIXME: trailing an if
		return y
	}
	fmt.Println(quoted, raw, r) // a plain comment
	return x
}
