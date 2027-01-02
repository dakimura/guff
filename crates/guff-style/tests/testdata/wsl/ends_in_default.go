package wsl

// The comment map gives a comment away from everything else to the last node
// it visits. That is the `default:` itself when nothing is under it, so the
// comment counts as the end of the switch. No comment may follow the function:
// it would be the last one of that entry, and hide the one inside.

func EndsInDefault(x int) {
	switch x {
	case 1:
		println(1)
	default:

		// nothing to do
	}
}
