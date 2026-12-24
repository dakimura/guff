//go:build go1.23

// Package reads holds stores whose variable is mentioned again, but where the
// mention is no read of the stored value: only the control flow says so.
package reads

func use(...any) {}

func cond() bool { return true }

func num() int { return 1 }

func pair() (int, error) { return 0, nil }

func trim(s string) string { return s }

func seq(yield func(int) bool) { yield(1) }

func panicNext(x int) int {
	if cond() {
		x = 1 // want
		panic("x")
	}
	return x
}

func switchReturns(x int) int {
	if cond() {
		x = 1 // want
		switch num() {
		case 1:
			return 1
		default:
			return 2
		}
	}
	return x
}

func ifElseReturns(x int) int {
	if cond() {
		x = 1 // want
		if cond() {
			return 1
		} else {
			return 2
		}
	}
	return x
}

func constantLen() int {
	x := [3]int{1} // want
	x = [3]int{2}  // want
	return len(x)
}

func rangeHeaderStores(xs []int) int {
	x := 0
	for x = range xs { // want
		return 1
	}
	return x
}

func endlessLoop(x int) int {
	if cond() {
		x = 1 // want
		for {
			use(1)
		}
	}
	return x
}

func gotoOut(x int) int {
	if cond() {
		x = 1 // want
		goto end
	}
	use(x)
end:
	return 1
}

func typeSwitchVar(v any) {
	switch t := v.(type) {
	case int:
		use(t)
		t = 1 // want
	case string:
		t = "a" // want
		t = "b"
		use(t)
	default:
		use(t)
	}
}

func shadowed(v any) int {
	x := num()
	if cond() {
		x := num()
		use(x)
		use(func() int { return x })
	}
	use(x)
	x = 2 // want
	return 1
}

func ifInit() error {
	if n, err := pair(); err != nil {
		use(n)
		err = nil // want
	}
	n, err := pair() // want 2
	if n, err = pair(); err != nil && n > 0 {
		return err
	}
	return nil
}

func ifInitSecondValue() {
	n, err := 0, error(nil) // want 2
	if n, err = pair(); n > 0 {
		err = nil // want
		return
	}
	use(err)
}

func loopVarStep(xs []int) {
	for i := 0; i < len(xs); i++ {
		if cond() {
			i++ // want
			return
		}
		if cond() {
			i++
			continue
		}
		i-- // want
		i = num()
	}
}

func rangeMap(m map[string]int) string {
	k, v := "", 0 // want
	for k, v = range m {
		use(k, v)
		v = 1 // want
	}
	return k
}

func rangeString(s string) {
	for i, r := range s { // want
		use(i)
		i = 1 // want
		r = 'a'
		use(r)
	}
}

func rangeChan(ch chan int) int {
	x := 1
	for x = range ch { // want
		x = 2
	}
	return x
}

func rangeSliceNoKey(xs []int) int {
	for range xs {
		return 1
	}
	return 2
}

func rangeFuncBreakLabel() int {
L:
	for range seq {
		w := num()
		for cond() {
			w = 1 // want
			break L
		}
		return w
	}
	return 1
}

func rangeFuncContinueLabel() int {
L:
	for x := range seq {
		for cond() {
			x = 1 // want
			continue L
		}
		switch {
		case cond():
			x = 2 // want
			break L
		}
		return x
	}
	return 1
}

func rangeFuncOuterLabel() int {
	x := 0
L:
	for cond() {
		for y := range seq {
			for range seq {
				y = 1
				continue L
			}
			use(y)
		}
		x = 1
	}
	return x
}

func selectStores(a, b chan int) int {
	x := 0 // want
	select {
	case x = <-a: // want
		return 1
	case x = <-b:
	}
	return x
}

func namedResult() (n int, err error) {
	n = 1 // want
	n, err = pair() // want
	if err != nil {
		n = 2 // want
		return 0, err
	}
	n = 3
	return
}

func deferredRead() (n int) {
	defer func() { use(n) }()
	n = 1
	n = 2
	return 3
}

func addressTaken() {
	x := 1
	p := &x
	x = 2
	x = 3
	use(p)
}

func typeParam[E any](t []E, d E) E {
	for i := range t {
		d = t[i] // want
		d = t[0]
		if cond() {
			d = t[1] // want
			panic("x")
		}
	}
	return d
}

type box[T any] struct{ v T }

func (b *box[T]) set(v T) {
	b.v = v
	v = b.v // want
}

func compound(s string) string {
	s = trim(s)
	s += "x" // want
	s = trim("y")
	s, t := s+"z", s // want
	use(t)
	return ""
}

func fallThrough(x int) int {
	switch num() {
	case 1:
		x = 1
		fallthrough
	case 2:
		use(x)
		x = 2 // want
	case 3:
		x = 3 // want
	}
	return 1
}

func inLiteral() func() int {
	return func() int {
		x := num()
		use(x)
		if cond() {
			x = 1 // want
			panic("x")
		}
		return x
	}
}

func recovered() (n int) {
	defer func() { _ = recover() }()
	n = 1 // want
	n = num()
	return n
}

func deadCode() int {
	x := 1 // want
	return 1
	use(x)
	return x
}

func removeAndReturn(lists [][]*int, v *int) {
	for _, is := range lists {
		for i, x := range is {
			if x == v {
				is, is[len(is)-1] = append(is[:i], is[i+1:]...), nil // want
				return
			}
		}
	}
}

// The variable of a type switch is stored on the way into each clause. Only a
// store on the line of the `switch` is exempt.
func splitTypeSwitch() {
	switch v := any(num());
	t := v.(type) { // want
	case int:
		use(t)
	case string:
		use()
	}
}

func splitTypeSwitchReads() {
	switch v := any(num());
	t := v.(type) {
	case int:
		use(t)
	}
}

func typeSwitchOnOneLine() {
	switch t := any(num()).(type) {
	case int:
		use(t)
	case string:
		use()
	}
}
