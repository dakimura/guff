package lines

func crlfBlock() int { /* a
b */
	x := 1
	return x
	// end
}

func crlfBlank() int {

	x := 1
	return x
	/* multi
	line
	*/
}

func crlfBlankEnd() int {
	/*
	*/
	return 1

}
