package godox

// TODO: non-ASCII code below sends the comment scan to its fallback.

func ünïcode() int {
	värde := 1 // FIXME: trailing a non-ASCII identifier
	return värde /* BUG: and in a block */
}

// TODO ✓ the keyword is followed by a multi-byte character.
