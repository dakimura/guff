package walk

// The key and value of a range statement are walked as the left-hand side of
// an assignment, so whatever is not a plain identifier is an expression with
// uses of its own.

type rec struct{ f int }

func rangeIndexKey(m map[int]int) {
	k := 1
	k = 2 // not flagged: m[k] reads k
	for m[k] = range 3 {
	}
}

func rangeIndexBoth(m map[int]int, xs []int) {
	i, j := 1, 2
	i, j = 3, 4 // not flagged
	for m[i], m[j] = range xs {
	}
}

func rangeIndexThenItself(xs []int, a []int) {
	i := 1
	i = 0 // not flagged: a[i] is read before i is written
	for a[i], i = range xs {
	}
	_ = i
}

func rangeField(xs []int) {
	s := rec{1}
	s = rec{2} // not flagged: s.f lets s escape
	for s.f = range xs {
	}
	s = rec{3}
}

func rangeDeref(xs []int, q *int) {
	p := q
	p = new(int) // not flagged: *p reads p
	for *p = range xs {
	}
}

func rangeParenKey(xs []int) {
	k := 1
	_ = k
	for (k) = range xs { // flagged: nothing reads k
	}
}

func rangeParenValue(xs []int) (v int) {
	for _, (v) = range xs {
	}
	return
}

func rangeDefine(xs []int) {
	for i, x := range xs {
		_ = x
		x = i // flagged
	}
}

func rangeNoKey(xs []int) {
	n := 1
	_ = n
	for range xs {
		n = 2 // flagged
	}
}

func rangeFunc(seq func(func(int, int) bool), m map[int]int) {
	k, v := 1, 2
	_ = v
	k, v = 3, 4 // not flagged: k; flagged: v
	for m[k], v = range seq {
	}
}

func rangeUnderDefer(xs []int, p *int) (n int) {
	defer func() { recover() }()
	n = 1 // not flagged: *p may panic
	for *p = range xs {
	}
	n = 2
	return
}
