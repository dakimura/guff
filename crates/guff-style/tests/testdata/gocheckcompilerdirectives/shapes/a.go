package shapes

// A has a long doc comment so that every later file starts at a different
// position than its own byte offsets would suggest in a scratch FileSet.
func A() {}

// go:embed a.txt
var _ = 1
