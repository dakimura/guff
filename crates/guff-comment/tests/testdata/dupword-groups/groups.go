package groups

import "fmt" // the the import

// Standalone lines form one group: foo the
// the bar is reported across the lines.
func A() {
	x := 1 // trailing ends with the
	// the next line is its own group, so no cross-line finding.
	y := 2 // first trailing ends with is
	// is this reported? only if it joined the group above.
	_ = x + y

	// blank line separates: ends with and

	// and this starts a new group.
	fmt.Println("a") /* same line one */ /* one more on the same line */
	// a a duplicate inside one comment.
}

/* block ends with that
*/
// that line follows the multi-line block in one group.
func B() int {
	return 1 /* trailing after
	return */ // the the inline
	// still inside the group? ends with go
}

// go go at the end of a body
var _ = func() int {
	// inner ends with to
	// to inner continued
	return 2
}() // call call trailing

const (
	// c1 doc ends with of
	c1 = 1 // of of trailing
	// c2 is is detached
	c2 = 2
)

/* one */ /* one */
// last comment ends with it
// it closes the file
