package walk

// go/parser gives the variable of a type switch one object for all clauses.

func tsClosureInOneClause(v any) {
	switch x := v.(type) {
	case int:
		f := func() { _ = x }
		f()
		x = 1 // not flagged: x escaped into the closure
	case string:
		x = "" // not flagged: the same object
	}
}

func tsAddressInOneClause(v any) {
	switch x := v.(type) {
	case int:
		_ = &x
	case string:
		x = "" // not flagged: &x above is the same object
		x = "a"
	}
}

func tsAddressInLaterClause(v any) {
	switch x := v.(type) {
	case string:
		_ = x
		x = "a" // not flagged: x escapes in the next clause
	case int:
		_ = &x
	}
}

func tsAllOverwrite(v any) {
	switch x := v.(type) { // flagged: every clause overwrites x first
	case int:
		x = 1
		_ = x
	case string:
		x = "a"
		_ = x
	default:
		x = nil
		_ = x
	}
}

func tsNoDefaultOverwrite(v any) {
	switch x := v.(type) { // flagged
	case int:
		x = 1
		_ = x
	}
}

func tsOneReads(v any) {
	switch x := v.(type) { // not flagged
	case int:
		x = 1
		_ = x
	default:
		_ = x
	}
}

func tsClauseIgnores(v any) (n int) {
	switch x := v.(type) {
	case int:
		n = x
		x = 3 // flagged
	case bool:
		n = 2
	}
	return
}

func tsNested(v, w any) {
	switch x := v.(type) {
	case int:
		switch x := w.(type) { // flagged: its own object
		case int:
			x = 2
			_ = x
		}
		_ = x
	}
}

func tsShadowsOuter(v any) int {
	x := 1
	switch x := v.(type) {
	case int:
		_ = x
		x = 2 // flagged: the inner x
	}
	return x
}

func tsMethodCall(v any) {
	switch x := v.(type) {
	case error:
		_ = x.Error()
	case string:
		x = "a" // not flagged: x.Error lets x escape
	}
}

func tsLabelled(v any) {
	n := 1
L:
	switch x := v.(type) {
	case int:
		for {
			n = x
			break L
		}
	default:
		n = 0
	}
	_ = n
}
