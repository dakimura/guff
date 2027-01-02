package wsl

// Not the same: `case 1:` has a child, which gets the comment.

func EndsInCase(x int) {
	switch x {
	case 2:
		println(1)
	case 1:

		// nothing to do
	}
}
