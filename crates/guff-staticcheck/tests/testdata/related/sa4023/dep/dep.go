package dep

type E struct{}

func (*E) Error() string { return "" }

var X int

func Get() error {
	var e *E
	if X > 0 {
		e = &E{}
	}
	return e
}

func Two() (int, error) { X++; return 1, (*E)(nil) }

type R struct{}

func (R) Get() error   { X++; return (*E)(nil) }
func (*R) PGet() error { X++; return (*E)(nil) }
