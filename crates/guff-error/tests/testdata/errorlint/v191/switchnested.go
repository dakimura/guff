package v191

// A type switch inside another one: the two fixes overlap, and golangci-lint
// drops every errorlint edit for the file — the value switch below included.
// It is a file of its own so that switch.go still shows the fixes applied.

func nested(err, other error) {
	switch e := err.(type) {
	case *PtrErr:
		switch o := other.(type) {
		case ValErr:
			use(e, o)
		}
	}
}

func valueSwitchBesideNested(err error) {
	switch err {
	case ErrS:
		use(1)
	}
}
