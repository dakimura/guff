// Package lined has a line directive.
package lined

//export before_line
func before_line() {}

//line lined.go:2
//export after_line
func after_line() {}

func plain_line() {}
