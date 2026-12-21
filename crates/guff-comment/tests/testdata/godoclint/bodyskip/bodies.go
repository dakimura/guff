// package bodyskip is documented with the wrong case.
package bodyskip

// F has a body full of comments.
func F() {
	// Deprecated: not a doc, a body comment.
	x := 1 // trailing in body
	_ = x
	/* block in body */
}
// G sits right after a closing brace.
func G() {}

func undocumented() {
	// only a body comment
}

// wrong name for H.
func H() {
	f := func() {
		// nested literal body
	}
	f()
}

// T is a type.
type T struct {
	// A field.
	A int // a
}

// M is a method on T.
func (T) M() { /* c */ }

// wrong name for N.
func (t *T) N() {
}

// deprecated: badly formatted, after a method.
func Old() {}

// Exported is undocumented properly.
//
// See [fmt.Println] and [strings.Repeat] and the long line that follows here to trip max len.
func Exported() {}
