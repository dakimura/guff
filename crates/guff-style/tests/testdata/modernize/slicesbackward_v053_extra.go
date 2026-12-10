package slicesbackwardextra

// Shapes around x/tools v0.53.0 slicesbackward that its own testdata does not
// spell out (PHASE10-LEDGER xtools #16-#18).

type holder struct{ items []int }

type ints []int

func (p *ints) reset() { *p = nil }

func (s ints) sum() int { return len(s) }

// The slice expression slices an array that the body slices again:
// IsAssignedOrAddressTaken says `a[:]` takes &a (#18), so no report.
func arraySliced() {
	var a [4]int
	for i := len(a[:]) - 1; i >= 0; i-- {
		println(a[:][i])
	}
}

// Same array, but the body only reads i: reported (no s[i] to replace).
func arraySlicedIndexOnly() {
	var a [4]int
	for i := len(a[:]) - 1; i >= 0; i-- {
		println(i)
	}
}

// A function literal declares its own s: that s[i] is another slice.
func shadowInFuncLit(s, other []int) {
	for i := len(s) - 1; i >= 0; i-- {
		println(s[i])
		func() {
			s := other
			println(s[i])
		}()
	}
}

// The value struct's field is assigned: no report.
func valueFieldAssigned(h holder) {
	for i := len(h.items) - 1; i >= 0; i-- {
		println(h.items[i])
		h.items = nil
	}
}

// The whole struct is assigned: no report.
func valueStructAssigned(h, g holder) {
	for i := len(h.items) - 1; i >= 0; i-- {
		println(h.items[i])
		h = g
	}
}

// Another holder's field is the same field object: no report.
func otherHolderFieldAssigned(h, g *holder) {
	for i := len(h.items) - 1; i >= 0; i-- {
		println(h.items[i])
		g.items = nil
	}
}

// Swap: no report.
func swapped(s, t []int) {
	for i := len(s) - 1; i >= 0; i-- {
		println(s[i])
		s, t = t, s
	}
	println(t)
}

// Address taken into a local: no report.
func addressIntoLocal(s []int) {
	for i := len(s) - 1; i >= 0; i-- {
		p := &s
		println(s[i], p)
	}
}

// Pointer-receiver method on the slice variable takes its address: no report.
func pointerMethod(s ints) {
	for i := len(s) - 1; i >= 0; i-- {
		println(s[i])
		s.reset()
	}
}

// Value-receiver method: reported.
func valueMethod(s ints) {
	for i := len(s) - 1; i >= 0; i-- {
		println(s[i], s.sum())
	}
}

// Assigned before the loop only: reported.
func assignedOutside(s []int) {
	s = append(s, 1)
	for i := len(s) - 1; i >= 0; i-- {
		println(s[i])
	}
}

// Value-variable names (#17): plural of a universe name, a keyword, `_`.
func names(lens, trues, ranges, _s, _xs, nils []int) {
	for i := len(lens) - 1; i >= 0; i-- {
		println(lens[i])
	}
	for i := len(trues) - 1; i >= 0; i-- {
		println(trues[i])
	}
	for i := len(ranges) - 1; i >= 0; i-- {
		println(ranges[i])
	}
	for i := len(_s) - 1; i >= 0; i-- {
		println(_s[i])
	}
	for i := len(_xs) - 1; i >= 0; i-- {
		println(_xs[i])
	}
	for i := len(nils) - 1; i >= 0; i-- {
		println(nils[i])
	}
}

// The first `v := s[i]` lends its name; v is reassigned but no other s[i].
func adoptedMutatedAlone(s []int) {
	for i := len(s) - 1; i >= 0; i-- {
		v := s[i]
		v++
		println(v)
	}
}

// The adopted name's address is taken and s[i] is read again: not adopted.
func adoptedAddressTaken(s []int) {
	for i := len(s) - 1; i >= 0; i-- {
		v := s[i]
		p := &v
		println(*p, s[i])
	}
}

// The preferred name "x" is used in the body only inside a replaced s[i]:
// still fresh.
func freshUseInsideReplaced(xs []int, x int) {
	for i := len(xs) - 1; i >= 0; i-- {
		println(xs[i+0*x-0*x])
	}
}

// The preferred name "x" is used elsewhere in the body: renamed.
func freshUsedElsewhere(xs []int, x int) {
	for i := len(xs) - 1; i >= 0; i-- {
		println(xs[i], x)
	}
}

// A composite literal is compared structurally: its s[i] is replaced.
func compositeLiteral() {
	for i := len([]int{1, 2, 3}) - 1; i >= 0; i-- {
		println([]int{1, 2, 3}[i])
	}
}

// A different literal is another slice: i is kept.
func compositeLiteralOther() {
	for i := len([]int{1, 2, 3}) - 1; i >= 0; i-- {
		println([]int{1, 2, 4}[i])
	}
}

var pkgArr [3]int

// A package-level array sliced in the body (#18): no report.
func packageArraySliced() {
	for i := len(pkgArr[:]) - 1; i >= 0; i-- {
		println(pkgArr[:][i])
	}
}
