package shapes

//line d.go:40
var lined = 1

//go:genrate after a line directive
var _ = lined

/*line d.go:90*/ var other = 2

// go:embed after a block line directive
var _ = other
