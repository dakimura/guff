// Package lined has no //line directive in this file: the baseline.
package lined

import (
	"encoding/json"
	"fmt"
	// "strings"
)

// +build ignore

//go:debug madvdontneed=1

// Wrong: the doc of Plain — with non-ASCII text, «ü», before the column.
func Plain() {
	//nospace comment after «ü»
	fmt.Println("plain")
	// fmt.Println("commented out code here")
}

// TODO
func todo() {}

// PlainT is not the doc of T0.
type T0 int

// PlainV is not the doc of V0.
var V0 = 1

//nolint:errcheck
func _() {}

// Stub ...
func Stub() {}

// Old is old.
//
// deprecated: use Plain.
func Old() {}

func cmpPlain(b bool) bool {
	if b == true {
		return true
	}
	return false
}

func zeroPlain() bool { return 0 == 0 }

func marshalPlain() { _, _ = json.Marshal(struct{ a int }{}) }

type RecvPlain int

func (a RecvPlain) M1() {}

func (b RecvPlain) M2() {}
