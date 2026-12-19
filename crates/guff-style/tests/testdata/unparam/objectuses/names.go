package objectuses

type S struct{ x, y int }

func work() int { return len(make([]int, 3)) }

func shadowLit(x int) int {
	g := func(x int) int { return x + 1 }
	return g(work())
}

func shadowBlock(x int) int {
	{
		x := work()
		return x
	}
}

func selectorName(x int, s S) int {
	return s.x + work()
}

func keyName(x int) S {
	return S{x: work()}
}

func assignOnly(x int) int {
	x = work()
	return 2
}

func incOnly(x int) int {
	x++
	return work()
}

func addrOnly(x int) *int {
	work()
	return &x
}

func keepShadow(x int) int {
	g := func(x int) { _ = x }
	g(work())
	return 1
}

func labelName(x int) int {
x:
	for {
		break x
	}
	return work()
}

func closureUse(x int) func() int {
	work()
	return func() int { return x }
}

func methodName(x int) int {
	var s T
	return s.x() + work()
}

type T struct{}

func (T) x() int { return 1 }

func typeSwitchShadow(x int, v any) int {
	switch x := v.(type) {
	case int:
		return x + work()
	}
	return work()
}

func rangeShadow(x int, xs []int) int {
	n := work()
	for _, x := range xs {
		n += x
	}
	return n
}

func deadUse(x int) int {
	return work()
	println(x)
	return 0
}

func Use() {
	_ = shadowLit(1) + shadowLit(2)
	_ = shadowBlock(1) + shadowBlock(5)
	_ = selectorName(1, S{}) + selectorName(2, S{})
	_, _ = keyName(1), keyName(2)
	_ = assignOnly(1) + assignOnly(3)
	_ = incOnly(1) + incOnly(3)
	_, _ = addrOnly(1), addrOnly(3)
	_ = keepShadow(1) + keepShadow(2)
	_ = labelName(1) + labelName(2)
	_, _ = closureUse(1), closureUse(2)
	_ = methodName(1) + methodName(2)
	_ = typeSwitchShadow(1, 2) + typeSwitchShadow(2, 3)
	_ = rangeShadow(1, nil) + rangeShadow(2, nil)
	_ = deadUse(1) + deadUse(2)
}
