package pkg

func id(x bool) bool { return x }

func fn() {
	var a, b, c, d bool
	var e, f, g int

	// Parentheses the non-recursive form keeps and "& simplify" drops.
	_ = !((a) && b)
	_ = !(a || (b))
	_ = !(((a)) && (b))
	_ = !(id((a)) && b)
	_ = !((e < f) && c)
	_ = !(a && (b || c))
	_ = !((a && b) || (c && d))

	// Same-operator right operands are rotated to the left, for any
	// operator — upstream does not check associativity.
	_ = !(a && (b && c))
	_ = !(a && (b && (c && d)))
	_ = !(a || (b || c) || d)
	_ = !(e-(f-g) > 0 && a)

	// The parent decides the outer parentheses: a binary expression or an
	// if/for/switch header, but not a ParenExpr or a call around the `!`.
	if !((a) && b) {
	}
	for !(a || (b)) {
	}
	switch !((a) && b) {
	}
	_ = c && !((a) && b)
	_ = !((a) && b) == c
	if (!((a) && b)) {
	}
	_ = id(!((a) && b))

	// Spread over lines.
	_ = !(a &&
		(b || c))

	// astutil.CopyExpr cannot copy a function literal: no diagnostic.
	_ = !(func() bool { return a }() && b)
	_ = !(id(a) && b)
}
