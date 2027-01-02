package unusedorder

// Seven fields of one name in seven used types, in an order that is not the
// alphabet's; upstream keeps the first three.
type Golf struct {
	mu int
}

type Bravo struct {
	mu int
}

type Echo struct {
	mu int
}

type Alpha struct {
	mu int
}

type Foxtrot struct {
	mu int
}

type Charlie struct {
	mu int
}

type Delta struct {
	mu int
}

// The same constant in seven functions.
func FnGolf() {
	const limit = 0
}

func FnBravo() {
	const limit = 1
}

func FnEcho() {
	const limit = 2
}

func FnAlpha() {
	const limit = 3
}

func FnFoxtrot() {
	const limit = 4
}

func FnCharlie() {
	const limit = 5
}

func FnDelta() {
	const limit = 6
}
