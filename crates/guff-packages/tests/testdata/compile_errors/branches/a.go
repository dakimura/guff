// Package branches has branch errors and type errors in two files.
package branches

var a int = "a"

func f() {
	goto L
	var a, b = func() {
		goto M
	}, 1
	c := 1
L:
}
