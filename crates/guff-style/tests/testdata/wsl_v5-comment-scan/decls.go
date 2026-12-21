package commentscan

import "fmt"

// Consecutive declarations: a spec with a Doc (inside parentheses) or a
// line Comment is never grouped; one without either is.

func plain() {
	var a = 1
	var b = 2
	fmt.Println(a, b)
}

func lineComment() {
	var a = 1 // trailing on the first
	var b = 2
	fmt.Println(a, b)
}

func lineCommentSecond() {
	var a = 1
	var b = 2 // trailing on the second
	fmt.Println(a, b)
}

func groupedDoc() {
	var (
		// doc of a
		a = 1
	)
	var b = 2
	fmt.Println(a, b)
}

func groupedLineComment() {
	var (
		a = 1 // trailing inside parens
	)
	var b = 2
	fmt.Println(a, b)
}

func ungroupedDocOnly() {
	x := 0
	// a lead comment of an ungrouped declaration is the GenDecl's
	var a = 1
	var b = 2
	fmt.Println(a, b, x)
}

func commentAfterParen() {
	var (
		a = 1
	) // after the closing paren
	var b = 2
	fmt.Println(a, b)
}

func freeCommentInsideGroup() {
	var (
		a = 1

		// free, ends a line before the paren

	)
	var b = 2
	fmt.Println(a, b)
}

func multiLineValue() {
	var a = []int{
		1, // inside the literal
		2,
	}
	var b = 2
	fmt.Println(a, b)
}

func multiLineValueTrailing() {
	var a = func() int {
		return 1
	}() // trailing after a multi-line value
	var b = 2
	fmt.Println(a, b)
}

func blockComment() {
	var a = 1 /* block
	spanning lines */
	var b = 2
	fmt.Println(a, b)
}

func blockBefore() {
	x := 0 /* block
	ending on the declaration's line */ ; var a = 1
	var b = 2
	fmt.Println(a, b, x)
}

func commentLineAbove() {
	var a = 1
	// above the second declaration only
	var b = 2
	fmt.Println(a, b)
}

func constsMixed() {
	const a = 1
	const b = 2 // trailing
	const c = 3
	var d = 4
	fmt.Println(a, b, c, d)
}

func three() {
	var a = 1
	var b = 2
	var c = 3 // trailing on the third
	var d = 4
	fmt.Println(a, b, c, d)
}

func inLiteral() {
	f := func() {
		var a = "// not a comment"
		var b = `/* nor this */`
		var c = '/'
		fmt.Println(a, b, c)
	}
	f()
}
