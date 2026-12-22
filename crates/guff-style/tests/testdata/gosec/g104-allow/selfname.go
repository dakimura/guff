// Package fmt wraps the standard one: a bare call is keyed by the name of the
// package it is written in.
package fmt

func Println() error { return nil }

func Fscanf() error { return nil }

func Other() error { return nil }

type t struct{}

func (t) Println() error { return nil }

func use(Printf func() error, v t) {
	Println()
	Printf()
	Fscanf()
	Other()
	v.Println()
	(Println)()
}
