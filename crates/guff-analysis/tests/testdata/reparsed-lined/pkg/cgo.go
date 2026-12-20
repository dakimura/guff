package lined

/*
int one(void) { return 1; }
*/
import "C"

import "encoding/json"

// +build ignore

//go:debug madvdontneed=1

// Wrong: the doc of One, in a cgo file.
func One() int {
	//nospace comment
	// fmt.Println("commented out code here")
	return int(C.one())
}

// TODO
func todoC() {}

// CgoT is not the doc of T4.
type T4 int

// CgoV is not the doc of V4.
var V4 = 1

//nolint:errcheck
func _() {}

// StubC ...
func StubC() {}

// OldC is old.
//
// deprecated: use One.
func OldC() {}

func cmpC(b bool) bool {
	if b == true {
		return true
	}
	return false
}

// Physically in a generated (cooked) file: SA4000, SA9005 and ST1016 ask
// code.IsGenerated, which ignores //line, and stay silent here.
func zeroC() bool { return 0 == 0 }

func marshalC() { _, _ = json.Marshal(struct{ a int }{}) }

type RecvC int

func (a RecvC) M1() {}

func (b RecvC) M2() {}
