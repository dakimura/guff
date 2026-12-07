package x

// nakedret measures with token.File.Position, which honours //line
// directives: the length is the difference of the *adjusted* lines, and a
// literal's `<func():N>` uses the adjusted line too.

func lineJumpsForward() (n int) {
	n = 1
//line linedir.go:200
	n = 2
	return
}

func lineJumpsBack() (n int) {
	n = 1
	n = 2
	n = 3
//line linedir.go:10
	n = 4
	return
}

func literalAfterDirective() (err error) {
//line linedir.go:500
	_ = func() (n int) {
		return
	}
	return
}
