package lined

//line gen.y:3

// +build ignore

//go:debug madvdontneed=1

// Wrong: the doc of A — after a //line into a non-Go file.
func A() {
	//nospace comment
	// fmt.Println("commented out code here")
}

// TODO
func todoA() {}

// AT is not the doc of T1.
type T1 int

// AV is not the doc of V1.
var V1 = 1

//line gen.y:400

//nolint:errcheck
func _() {}

// StubA ...
func StubA() {}

// OldA is old.
//
// deprecated: use A.
func OldA() {}

// WrongB: the doc of A2, past the end of the file's line table.
func A2() {
	//nospace again
	// fmt.Println("commented out code here")
}
