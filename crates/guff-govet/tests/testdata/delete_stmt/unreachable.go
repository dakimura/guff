// Package unreach holds the statements govet unreachable deletes.
package unreach

func g(...any) {}

func f(x int, c bool, ch chan int, v any) int {
	if c {
		return 1
		g()
	}
	if c {
		return 1; g()
	}
	if c {
		return 1; g(); g()
	}
	if c { return 1; g() }
	if c { return 1; /* a */ g() /* b */ }
	if c {
		return 1
		/* a */ g() /* b */ // c
	}
	if c {
		return 1 // a
		g() // b
		g() // c
	}
	if c {
		return 1
		{
			g()
		}
	}
	if c {
		return 1
		if c {
			g()
		} // a
	}
	if c {
		return 1
	L:
		g()
		if c {
			goto L
		}
	}
	switch {
	case c: return 1; g()
	case !c:
		return 1
		g() }
	select {
	case <-ch: return 1; g()
	case x = <-ch:
		return 1
		x = 1
	}
	for {
		continue
		g()
	}
	g()
	return 2
}
