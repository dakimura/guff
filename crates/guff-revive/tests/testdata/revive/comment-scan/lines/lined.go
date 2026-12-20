package lines

func beforeDirective() int {
	x := 1
	return x
}

//line lined.go:100
func afterDirective() int {
	// a comment after the directive
	x := 1
	return x

}

func afterDirective2() int {

	/* block
	comment */
	return 2
}

/*line other.go:7:1*/func inlineDirective() int {
	// one
	return 3
}
