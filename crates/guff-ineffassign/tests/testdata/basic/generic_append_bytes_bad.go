package basic

// A type parameter whose type set is {[]byte, string} may be spread into
// append([]byte, ...) — go/types' special case. A type checker that rejected
// it made the whole package ill-typed, and ineffassign skipped it: the dead
// store below went unreported.

func joinBytes[T ~[]byte | ~string](b []byte, s T) []byte {
	return append(b, s...)
}

func deadAfterGenericAppend() int {
	n := 1
	n = 2
	return n
}
