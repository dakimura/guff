package shapes

// Docs that sit right after a function body: the body holds braces in
// strings, runes, raw strings and comments, and ends in a comment.

// F does things.
func F() {
	s := "}{ // not a comment"
	r := '}'
	q := `}
{`
	_, _, _ = s, r, q
	/* } */
	if true {
		_ = 1
	}
	// trailing }
}
// does something.
func Bad1() {}

// a type.
type Bad2 struct {
	// field doc.
	X func() int
}
// value.
var Bad3 = func() int {
	// A type inside a function literal: upstream does not descend.
	// not a doc.
	type Inner int
	var _ Inner
	return 1
}()

// limit.
const Bad4 = 3
