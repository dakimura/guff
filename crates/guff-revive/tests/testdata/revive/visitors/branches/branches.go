// Package branches holds the shapes on which revive's own visitors stop, skip
// or come back: which nested statements a rule still sees is part of its
// behaviour, and none of these rules walks a file from top to bottom.
package branches

func work(...any) {}

// boolean keeps flag-parameter, which has its own functions, out of here.
type boolean = bool

// identical-branches: only function declarations, and not the condition of an
// `if` that has a plain `else`.
var pkgLevel = func(a boolean) {
	if a {
		work(1)
	} else {
		work(1)
	}
}

func identicalBranches(a boolean) {
	if func() bool {
		if a {
			work(1)
		} else {
			work(1)
		}
		return a
	}() {
		work(2)
	} else {
		if a {
			work(3)
		} else {
			work(3)
		}
	}
	if a {
	} else {
	}
	if a {
		work(func(x int) int {
			return x
		})
	} else {
		work(func(x int) int { return x })
	}
}

func ifElseIf(a, b, c int) {
	if a == 1 {
		work(1)
	} else if b == 1 {
		work(2)
	} else if c == 1 {
		work(1)
	} else if a == 1 {
		work(2)
	} else {
		work(1)
	}
	if a == 1 && b == 2 {
		work(1)
	} else if c == 1 {
		work(1)
	}
	if v := a; v == 1 {
		work(1)
	} else if v := b; v == 1 {
		work(4)
	}
	if a == 1 {
		if b == 1 {
			work(5)
		} else if b == 1 {
			work(6)
		}
	} else if a == 2 {
		work(7)
	}
}

var pkgChain = func(a int) {
	if a == 1 {
		work(1)
	} else if a == 1 {
		work(1)
	}
}

func identicalSwitch(a, b int, i any) {
	switch a {
	case 1:
		work(1)
	case 2:
		work(1)
	case 3:
		work(1)
	default:
		work(1)
	}
	switch {
	case a == 1:
		work(1)
	case b == 1, a == 1:
		work(2)
	case a == 1:
		work(3)
	}
	switch i.(type) {
	case int:
		work(1)
	case string:
		work(1)
	}
	switch a {
	case 1:
		switch b {
		case 5:
			work(8)
		case 6:
			work(8)
		}
	}
	switch a {
	case b, b + 1:
	case b + 1:
	}
}

// useless-fallthrough: a switch with a tag is a dead end, except for the
// clause that was reported.
func uselessFallthrough(a, b int) {
	switch a {
	case 1:
		fallthrough
	case 2:
		switch b {
		case 1:
			fallthrough
		case 2:
			work()
		}
	case 3:
		// Someone wrote down why.
		fallthrough
	case 4:
		fallthrough // and here
	case 5:
		fallthrough
	default:
		work()
	}
	switch {
	case a == 1:
		fallthrough
	case a == 2:
		switch b {
		case 7:
			fallthrough
		case 8:
			work()
		}
	}
	_ = func() {
		switch a {
		case 1:
			fallthrough
		case 2:
		}
	}
}

var pkgSwitch = func(a int) {
	switch a {
	case 1:
		fallthrough
	case 2:
	}
}

// unnecessary-stmt: a break ends a clause whatever the number of values.
func unnecessary(a int, i any) {
	switch a {
	case 1, 2, 3:
		work()
		break
	case 4:
		break
	default:
		break
	}
	switch i.(type) {
	case int, string:
		break
	}
	switch i.(type) {
	case int:
		work()
	}
}

// useless-break: one flag for "in a loop", cleared by the end of any loop.
func uselessBreak(n int, ch chan int) {
	for i := 0; i < n; i++ {
		switch n {
		case 1:
			work()
			break
		}
		for range n {
		}
		switch n {
		case 2:
			break
		}
	}
	for range n {
		_ = func() {
			select {
			case <-ch:
				break
			}
		}
	}
	switch n {
	case 1:
		switch n {
		case 2:
			break
		}
	}
}

func nesting(a boolean, n int) {
	if a {
		if a {
			for range n {
				switch n {
				case 1:
					if a {
						if a {
							work()
						}
					}
				}
			}
		} else if n == 1 {
			for {
				if a {
					select {}
				}
				if a {
					for range n {
						if a {
							work()
						}
					}
				}
			}
		}
	}
	_ = func() {
		if a {
			for {
				if a {
					if a {
						for {
							if a {
								work()
							}
						}
					}
				}
			}
		}
	}
}

func complexity(a, b, c boolean, n int) int {
	if a && b || c && a {
		work()
	} else if a || b {
		for i := 0; i < n && a; i++ {
			switch t := n; t {
			case 1:
				if a && !b && (c || a) {
					work()
				}
			}
		}
	} else {
		work()
	}
outer:
	for range n {
		if a {
			continue outer
		}
		func() {
			if b {
				work()
			}
		}()
		select {
		default:
			goto done
		}
	}
done:
	return n
}

func complexityRecursive(n int) int {
	if n == 0 {
		return 0
	}
	return complexityRecursive(n-1) + complexityRecursive(n-2)
}
