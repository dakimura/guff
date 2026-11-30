package dep

// Functions of another package are compared from ../extra.go. Upstream reads
// their nilness from the imported fact, and never thinks them trivial: an
// imported function has no source in the importer's IR.

type E struct{}

func (*E) Error() string { return "e" }

// Trivial here, but not from the importer.
func TypedNil() error {
	var p *E
	return p
}

func Maybe(b bool) error {
	var p *E
	if b {
		p = &E{}
	}
	return p
}

func Pair(b bool) (int, error) {
	var p *E
	if b {
		p = &E{}
	}
	return 1, p
}

// An untyped nil can come back: the outer nilness is MaybeNil.
func Plain(b bool) error {
	if b {
		return &E{}
	}
	return nil
}
