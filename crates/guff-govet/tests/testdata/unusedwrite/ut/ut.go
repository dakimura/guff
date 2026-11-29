// Package ut imports unsafe only from its test file: the non-test variant is
// still analyzed.
package ut

type S struct{ F int }

func W() {
	var s S
	s.F = 1
}
