// Linedir has line directives. lower
package shapes

// Before the directive. lower
func Before() {}

//line other.go:200
// After the directive points elsewhere. lower
func After() {}

//line linedir.go:2
// Back to an earlier line. lower
func Back() {}
