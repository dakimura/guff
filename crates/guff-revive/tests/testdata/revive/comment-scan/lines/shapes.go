package lines

// A comment inside a block keeps the first and last lines from being blank.
func commentFirst() int {
	// leading
	x := 1
	return x
	// trailing
}

func blankFirst() int {

	x := 1
	return x
}

func blankLast() int {
	x := 1
	return x

}

func blockCommentSpansIntoBlock() int { /* opens here
	and covers the first line */

	x := 1
	return x
}

func multiLineBlockFirst() int {
	/*
		a block comment
	*/
	x := 1
	/* last */
	return x
	/*
		trailing block
	*/
}

func trailingOnLastLine() int {
	x := 1
	return x // trailing comment on the statement
}

func stringLooksLikeComment() string {

	s := "// not a comment"
	r := `/* raw
not a comment */`
	return s + r

}

func runeAndDivide(a, b int) int {
	_ = '/'
	return a / b /* inline */
}

func ifBlocks(a int) int {
	if a > 0 {
		// only a comment then a statement
		return 1
		/* done */
	}
	if a < 0 {

		return -1
		/* x */

	}
	return 0
}
