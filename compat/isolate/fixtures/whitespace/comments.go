package p

// Comments inside a block change what counts as its first / last content.
// guff loads bodies without comments and re-scans the file for them, so each
// shape here pins one branch of that comment handling.

func use(...any) {}

func CommentAfterBlankLeading() {

	// a comment, then the code
	use(1)
}

func CommentBeforeBlankLeading() {
	// a comment, then a blank line

	use(1)
}

func BlankCommentBlankLeading() {

	// between two blank lines

	use(1)
}

func OpeningLineComment() { // on the brace line

	use(1)
}

func OpeningLineBlockComment() { /* spans
	two lines */

	use(1)
}

func OpeningLineShortBlockComment() { /* one line */

	use(1)
}

func CommentBeforeBlankTrailing() {
	use(1)
	// a comment, then a blank line

}

func CommentAfterBlankTrailing() {
	use(1)

	// a comment after the blank line
}

func BlockCommentTrailing() {
	use(1)
	/* a block
	   comment */

}

func OnlyComment() {

	// nothing but a comment

}

func SlashesInStrings() {

	use("http://example.com/*not a comment*/", `raw // too`, '/')
}

func NestedIf(a bool) {
	if a {

		// inside the if
		use(1)
	}
	if a {

		use(1) // trailing comment on the statement

	}
}

func MultiLineIfWithComment(a, b bool) {
	if a &&
		b {
		// a comment directly after the header
		use(1)
	}
	if a &&
		b {

		// blank line, then comment
		use(1)
	}
}

func MultiLineFuncWithComment(
	a int,
) {
	// comment first
	use(a)
}

func FuncLitComment() {
	f := func() {

		// inside a func literal
		use(1)
	}
	g := func() {

		use(1)
	}
	use(f, g)
}
