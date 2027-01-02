// Package labels has misuses of labels.
package labels

func undeclared() {
	goto L
	for {
		break M
		continue N
	}
}

func unused() {
L:
M:
	for {
	}
}

func dup() {
L:
	for {
		break L
	}
L:
	for {
		break L
	}
}

func dupForward() {
	goto L
L:
	{
	L:
	}
}

func notLoop() {
L:
	if true {
		for {
			break L
		}
	}
M:
	switch {
	default:
		for {
			continue M
		}
	}
N:
	for {
	}
	for {
		break N
	}
}

func nestedLabel() {
A:
B:
	for {
		break A
	}
	goto B
}

func block() {
L:
	{
		for {
			break L
		}
	}
}

func elseFor(b bool) {
L:
	if b {
	} else {
		for {
			continue L
		}
	}
}
