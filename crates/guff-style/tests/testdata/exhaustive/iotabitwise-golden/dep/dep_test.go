package dep

// Members declared in a test file belong to the package only under test:
// shapes, which imports plain dep, must not ask for them.
const (
	D9 D = 9 + iota
	G0 G = iota
	G1
)

// Inside the package under test they are members.
func td(v D) {
	switch v {
	case D0:
	}
}

func tg(v G) {
	switch v {
	case G0:
	}
}
