// Package jumps has every goto that go/types rejects.
package jumps

func overVar() {
	goto L
	var x int
	_ = x
L:
}

func overDefine() {
	goto L
	x := 1
	_ = x
L:
}

func outOfBlockOver(b bool) {
	if b {
		goto L
	}
	var x int
	_ = x
L:
}

func twice(b bool) {
	if b {
		goto L
	}
	goto L
	var x, y = 1, 2
	z := 3
	_, _, _ = x, y, z
L:
	goto L
}

func intoIf(b bool) {
	goto L
	if b {
	L:
	}
}

func intoElse(b bool) {
	goto L
	if b {
	} else {
	L:
	}
}

func intoFor() {
	for {
	L:
	}
	goto L
}

func intoSwitch(n int) {
	switch n {
	case 1:
		goto L
	case 2:
	L:
	}
}

func intoTypeSwitch(v any) {
	goto L
	switch v.(type) {
	case int:
	L:
	}
}

func intoSelect(c chan int) {
	goto L
	select {
	case <-c:
	L:
	}
}

func intoBlockOverVar() {
	goto L
	var x int
	_ = x
	{
	L:
	}
}

func lit() {
	goto L
	func() {
	L:
	}()
	_ = func() {
		goto M
		y := 1
		_ = y
	M:
	}
}

func nested() {
	goto M
L:
	for {
		x := 1
		_ = x
	M:
		break L
	}
}

func labeledDecl() {
	goto L
D:
	x := 1
	_ = x
	goto D
L:
}
