package embedlitextra

// Shapes beyond x/tools v0.52 testdata/src/embedlit, one per branch of
// embedlitUnnest / embedlitCombine that the upstream file does not reach.

type A struct {
	a int
	B
}

type B struct {
	b int
	C
}

type C struct {
	c int
}

type F struct{ f int }
type G struct{ f int }
type H struct {
	F
	G
}

type Gen[T any] struct{ v T }
type HasGen struct{ Gen[int] }

type V struct{ x, y int }
type X struct{ *V }

func use(...any) {}

// Pattern A: which literals are visited.
var (
	_ = []A{{B: B{b: 1}}}                // elided element of a slice
	_ = []*A{{B: B{b: 1}}}               // elided &A element: the literal's type is *A
	_ = &A{B: B{b: 1}}                   // under &
	_ = map[string]A{"k": {B: B{b: 1}}}  // a map value is a KeyValueExpr value: never visited
	_ = map[string]A{"k": A{B: B{b: 1}}} // same, with the type spelled
	_ = A{B: B{c: 1}}                    // inner key is itself promoted (B.C.c)
	_ = HasGen{Gen: Gen[int]{v: 1}}      // generic embedded type
	_ = X{V: &V{x: 1}}                   // pointer embed: value is not a composite literal
	_ = A{B: (B{b: 1})}                  // parenthesized: not a composite literal
)

func patternA() {
	use(A{B: B{b: 1}})
	use(A{ // comment ending exactly at the key below
		/* touching */B: B{b: 1},
	})
	use(A{B: B{/* touching the brace */ b: 1}})
	use(A{B: B{b: 1 /* before the closing brace */}})
	use(A{
		B: B{b: 1,
		},
	})
	use(A{
		a: 1, B: B{
			b: 2,
		},
	})
}

// Pattern B.
func patternB() {
	switch {
	case true:
		t := A{a: 1} // case clause body
		t.b = 2
	}

	var (
		t2 = A{a: 1} // one spec in parentheses
	)
	t2.b = 2

	var (
		t3a = A{a: 1} // two specs: nope
		t3b = 0
	)
	t3a.b = 2
	_ = t3b

L:
	t4 := A{a: 1} // labeled: no sibling
	t4.b = 2
	_ = t4
	goto L

	if t5 := (A{a: 1}); t5.a > 0 { // if init: no sibling statement
	}

	t6 := &A{a: 1} // under &: nope
	t6.b = 2

	t7 := H{}
	t7.F.f = 1 // selector of a selector: nope

	t8 := A{a: 1} // stops at the compound assignment
	t8.b = 2
	t8.c += 3

	t9 := A{a: 1, /* x, y */} // trailing comma before a comment
	t9.b = 2

	t10 := A{a: 1 /* x, y */,
	}
	t10.b = 2

	t11 := HasGen{}
	t11.v = 1

	t12 := A{a: 1}
	t12.b = 2
	t12.B = B{} // conflicts with b: the run stops before it

	t13 := X{}
	t13.V = &V{}
	t13.x = 1 // through the pointer: stops here

	select {
	default:
		t14 := A{a: 1} // comm clause body
		t14.c = 2
	}

	func() {
		t15 := A{a: 1}
		t15.b = func() int { t15 := 0; return t15 }() // a different t15
	}()
}

// A for statement's init: upstream's NextSibling skips a missing condition and
// lands on the post statement. (A named type needs parentheses there, and a
// parenthesized literal is not the assignment's direct operand.)
func forInit() {
	for t := (A{a: 1}); ; t.b = 2 { // parenthesized: nope
		break
	}
	for t := struct{ B }{}; ; t.b = 2 {
		break
	}
	for t := struct{ B }{}; t.b < 3; t.b = 2 { // condition in between: nope
		break
	}
	for t := struct {
		B
		a int
	}{a: 1}; ; t.b = 2 {
		break
	}
}
