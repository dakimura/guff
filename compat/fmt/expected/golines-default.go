package tags

// Nothing here is too long; the tags are aligned all the same, and that takes a
// round trip which has to put every comment back.

type Blocks struct {
	A        int            `json:"a"    yaml:"aaaa"`
	B        map[string]int `json:"bbbb" yaml:"b"    db:"x"`
	Embedded `                           yaml:"e"`

	C chan int   `yaml:"after" json:"blank"`
	D <-chan int `             json:"d"`
	// A comment starts another block.
	E        []*int `json:"e"       yaml:"eeeeeeee"`
	F        pkg.T  `json:"ffffff"  yaml:"f"`
	Embedded `json:"unknown" yaml:"width"`
}

type Values struct {
	A int `json:"\téA"           yaml:"日本"` // trailing
	B int `json:"b" json:"twice" yaml:"é"`
	C int "json:\"quoted\" yaml:\"c\""
	D int `json:"spaces"         yaml:"d"`
	E int
}

type Wrong struct {
	A int `json:"a" yaml:"aaaa"`
	B int `json:"bbbb" yaml:b`
}

type Escape struct {
	A int `json:"a" yaml:"aaaa"`
	B int `json:"\é" yaml:"b"`
}

type Nested struct {
	Inner struct {
		A int `json:"a" yaml:"aaaa"`
		B int `json:"bbbb" yaml:"b"`
	} `json:"inner" yaml:"i"`
}

func f() {
	type local struct {
		A int `json:"a"    yaml:"aaaa"`
		B int `json:"bbbb" yaml:"b"`
	}
	_ = struct {
		A int `json:"a" yaml:"aaaa"`
		B int `json:"bbbb" yaml:"b"`
	}{}
	if x /* cond */ {
		g()

		// hanging, in the block
	}
	// hanging, below it

	switch x {
	case 1:
		// alone in a clause
	case 2: // on its line
		g( // after the parenthesis
			1 /* between */, 2,
			// before the closing one
		)
		// below the last statement
	// at the level of the clauses
	default:
	}

	for /* a */ i := /* b */ 0; i < 1; i++ /* c */ { // d
	}

	return // e
	// the last one
}

func ( /* recv */ t T) m( /* params */ ) /* result */ (int /* named */, error) { return 0, nil } // tail

var (
	// lead

	a = 1 // one
	/* before */ b, c int = 2, 3

	// dangling
)
