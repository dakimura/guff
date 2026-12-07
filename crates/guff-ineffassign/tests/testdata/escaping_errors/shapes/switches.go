package shapes

// Switch and select shapes (gordonklaus/ineffassign builder.swtch and the
// SelectStmt case): a `default` clause means the statement cannot be skipped,
// and a label belongs to the switch or select it is on.

var b bool
var n int
var ch chan int

func switchDefault() {
	x := 1 // upstream: dead (default covers)
	switch n {
	case 1:
		x = 0
	default:
		x = 0
	}
	_ = x
}

func switchDefaultFirst() {
	x := 1
	switch n {
	default:
		x = 0
	case 1:
		x = 0
	}
	_ = x
}

func switchNoDefault() {
	x := 1 // live
	switch n {
	case 1:
		x = 0
	}
	_ = x
}

func switchFallIntoDefault() {
	x := 1
	switch n {
	case 1:
		x = 2
		fallthrough
	default:
		_ = x
		x = 3
	}
	_ = x
}

func switchListReads() {
	x := 1
	y := 0
	switch n {
	case y:
		x = 0
	case 2:
		y = 5
	default:
		x = 0
	}
	_ = x
}

func switchListReadsLater() {
	y := 0 // read by second case's list only after the first failed
	switch n {
	case 1:
		y = 3
	case y:
	}
}

func typeSwitchDefault(v any) {
	x := 1
	switch v.(type) {
	case int:
		x = 0
	default:
		x = 0
	}
	_ = x
}

func selectDefault() {
	x := 1
	select {
	case <-ch:
		x = 0
	default:
		x = 0
	}
	_ = x
}

func selectNoDefault() {
	x := 1
	select {
	case <-ch:
		x = 0
	case ch <- 1:
	}
	_ = x
}

func selectRecvAssign() {
	v := 1
	select {
	case v = <-ch:
	default:
	}
	_ = v
}

func selectRecvDefine() {
	x := 1
	select {
	case x := <-ch:
		_ = x
	default:
		x = 2
	}
	_ = x
}

func labeledSwitch() {
	x := 1
L:
	switch n {
	case 1:
		for {
			x = 2
			break L
		}
	default:
		x = 0
	}
	_ = x
}

func labeledSelect() {
	x := 1
L:
	select {
	case <-ch:
		for {
			x = 2
			if b {
				break L
			}
			x = 3
			break
		}
	default:
		x = 0
	}
	_ = x
}

func labeledSwitchContinue() {
	x := 0
L:
	for i := 0; i < 3; i++ {
		switch i {
		case 1:
			x = 1
			continue L
		default:
			x = 2
		}
		_ = x
	}
}

func emptySelect() {
	x := 1
	if b {
		select {}
	}
	x = 2
	_ = x
}
