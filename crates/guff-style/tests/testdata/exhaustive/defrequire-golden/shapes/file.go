package shapes

type E int

const (
	A E = iota
	B
	C
)

// No default, some cases missing: two findings on one line.
func missingSome(e E) {
	switch e {
	case A:
	}
}

// No default, every case listed: only the default is missing.
func allListed(e E) {
	switch e {
	case A, B, C:
	}
}

// A default and missing cases: only the cases are missing.
func withDefault(e E) {
	switch e {
	case A:
	default:
	}
}

// No case at all.
func empty(e E) {
	switch e {
	}
}

// Enforced and missing cases.
func enforced(e E) {
	//exhaustive:enforce
	switch e {
	case B:
	}
}

// defrequire=0 turns the default check off for this switch.
func defOff(e E) {
	//exhaustive:defrequire=0
	switch e {
	case C:
	}
}

// Two switches on one line: uniq keeps the first finding of the line.
func oneLine(e E) {
	switch e { case A: }; switch e { case A, B, C: }
}

// Nested switch in a case body.
func nested(e, f E) {
	switch e {
	case A:
		switch f {
		case B:
		}
	}
}
