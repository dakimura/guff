//line b.go:30

package lined

import (
	"os"
	// "strings"
)

// +build ignore

//go:debug madvdontneed=1

// Wrong: the doc of B — after a //line into a .go file.
func B() {
	//nospace comment
	_ = os.Args
	// fmt.Println("commented out code here")
}

// TODO
func todoB() {}

// BT is not the doc of T2.
type T2 int

// BV is not the doc of V2.
var V2 = 1

//nolint:errcheck
func _() {}

// StubB ...
func StubB() {}
