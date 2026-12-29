// Package p2 has what p uses.
package p2

import "errors"

var (
	Errabc = errors.New("a")
	Err日本  = errors.New("b")
	Erré1  = errors.New("c")
	ErrK   = errors.New("kelvin")
	Err_9  = errors.New("d")
)

type (
	Étoile struct{ A, B int }
	Abc    struct{ A, B int }
	A9     struct{ A, B int }
	Aſ     struct{ A, B int }
)

type (
	Color int
	É色    int
)

const (
	Red Color = iota
	Blu青
	Green9
)

const (
	U É色 = iota
	V色
	Wab
)

type Iface interface{ Do() error }
type Iface色 interface{ Do() error }

func Abcf(n ...any) error { return nil }
func Été(n ...any) error  { return nil }
func Kel(n ...any) error  { return nil }
func F٣(n ...any) error   { return nil }
func F_3(n int) error     { return nil }
func Logſ(n ...any) error { return nil }
