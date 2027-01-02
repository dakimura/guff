package wsl

// Not gofmt'ed on purpose: comments on the lines of the braces.

func LeadingOnTheLastLine() {

	/* above */ println(1) /* below */ }

func LeadingOnTheLastLineAlone() {

	/* above */println(1) }

func LeadingGroups() {
	// first

	/* above */ println(1) }

func InsideTheFirst() { println( /* inside */ 1)

	println(2)

}
