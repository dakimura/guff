// What the first statement of a loop (QF1006) and a declaration followed by an
// `if` (QF1007) look like to the pattern matcher. Every finding in the golden is
// golangci-lint 2.16.0's own. Not gofmt'd: it would drop
// the parentheses around a condition.

package lifts

type V struct{ b bool }

func loops(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) {
	for {
		if a {
			break
		}
		n++
	}
	for {
		{
			if a {
				break
			}
		}
		n++
	}
	for {
		if a {
			{
				break
			}
		}
		n++
	}
	for {
		if a {
			break
		} else {
		}
		n++
	}
	for {
		if ((a)) {
			break
		}
		n++
	}
	for {
		if <-c {
			break
		}
		n++
	}
	for {
		if a := b; a {
			break
		}
		n++
	}
	for {
		if a {
			break
		} else {
			n++
		}
		n++
	}
	for {
		if a {
			n++
			break
		}
		n++
	}
	for {
		if a {
			continue
		}
		n++
	}
	for {
		{
			if a {
				break
			}
			n++
		}
		n++
	}
	for {

		if a {
			break
		}
		n++
	}
	for {
		n++
		if a {
			break
		}
		n++
	}
	for {
		if a && !b || n > 1 {
			break
		}
		n++
	}
	for {
		{
			{
				if n == 1 {
					{
						break
					}
				}
			}
		}
		n++
	}
}

func loopAlone(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) {
	for {
		if a {
			break
		}
	}
	for {
		{
			if a {
				break
			}
		}
	}
	for {
		{
			{
				if a {
					break
				}
				n++
			}
		}
	}
	for {
		if a {
			break
		}
	}
	for b {
		if a {
			break
		}
	}
	for ; ; n++ {
		if a {
			break
		}
	}
}

func loopLabels(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) {
outer:
	for {
		if a {
			break outer
		}
		for {
			if b {
				goto L
			}
		L:
			if a {
				break
			}
		}
		for {
			goto M
		M:
			if a {
				break
			}
		}
	}
	for {
	N:
		if a {
			break
		}
		if b {
			goto N
		}
	}
}

func merge0(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) {
	x := false
	if a {
		x = true
	}
	_ = x
}

func merge1(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) {
	x := true
	if a {
		x = false
	}
	_ = x
}

func merge2(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) {
	x := (false)
	if a {
		x = (true)
	}
	_ = x
}

func merge3(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) {
	x := false
	if a {
		(x) = true
	}
	_ = x
}

func merge4(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) {
	x := true
	if (n > 1) {
		x = false
	}
	_ = x
}

func merge5(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) {
	x := false
	{
		if a {
			x = true
		}
	}
	_ = x
}

func merge6(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) {
	x := false
	if a {
		{
			x = true
		}
	}
	_ = x
}

func merge7(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) {
	x := false
	if a {
		x = true
	} else {
	}
	_ = x
}

func merge8(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) {
	x := false
	if a {
		x = true
	} else {
		n++
	}
	_ = x
}

func merge9(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) {
	x := false
	if a {
		x = false
	}
	_ = x
}

func merge10(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) {
	x := false
	if a := b; a {
		x = true
	}
	_ = x
}

func merge11(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) {
	x := false
	if a {
		x := true
		_ = x
	}
	_ = x
}

func merge12(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) {
	x := false
	if a {
		b = true
	}
	_ = x
}

func merge13(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) {
	x := false
	if a {
		x = !false
	}
	_ = x
}

func merge14(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) {
	x := true
	if <-c {
		x = false
	}
	_ = x
}

func merge15(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) {
	x := true
	if !a {
		x = false
	}
	_ = x
}

func merge16(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) {
	var x = false
	if a {
		x = true
	}
	_ = x
}

func merge17(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) {
	x := false
	if a {
		x = true
		n++
	}
	_ = x
}

func merge18(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) {
	x := false
	n++
	if a {
		x = true
	}
	_ = x
}

func mergeLabels(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) {
	if b {
		goto L
	}
	n++
L:
	x := false
	if a {
		x = true
	}
	_ = x
	y := false
	goto M
M:
	if a {
		y = true
	}
	_ = y
	z := false
N:
	if a {
		z = true
	}
	if z {
		goto N
	}
}

func mergeShadow(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) {
	true := b
	x := true
	if a {
		x = false
	}
	y := false
	if a {
		y = true
	}
	_, _ = x, y
}

func mergeLit(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) {
	_ = func() {
		x := false
		{
			if a {
				x = true
			}
		}
		_ = x
	}
	if b {
		x := false
		if a {
			x = true
		}
		_ = x
	}
}
