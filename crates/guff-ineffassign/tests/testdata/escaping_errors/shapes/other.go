package shapes

// not flagged: a package-level `var x error` escapes when it is declared,
// whichever file the function using it is in.
var otherFileErr error

func otherFile() error {
	sink(&otherFileErr)
	otherFileErr = f()
	otherFileErr = f()
	return otherFileErr
}
