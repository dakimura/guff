// guff's own shapes for exhaustive v0.18's nodeComments. Every line comment
// that is not a doc is a directive with an argument.
package shapes

type E int

const (
	A E = iota
	B
)

// Grouped declaration with a doc: the doc is the first spec's previous
// sibling, so the comment on the `var (` line counts for it.
var ( //exhaustive:ignore paren-line-with-doc
	m0 = map[E]int{A: 0}
	m1 = map[E]int{A: 0}
)

var ( //exhaustive:ignore paren-line-no-doc
	m2 = map[E]int{A: 0}
)

//exhaustive:ignore gendecl-doc
var m3 = map[E]int{A: 0}

var m4 = map[E]int{A: 0} //exhaustive:ignore valuespec-comment

var /* c */ m5 = map[E]int{A: 0}

//exhaustive:ignore blank-line-before-gendecl

var m6 = map[E]int{A: 0}

func f(e E) {
	//exhaustive:ignore local-gendecl-doc
	var l0 = map[E]int{A: 0}

	l1 := map[E]int{A: 0} //exhaustive:ignore assign-line-comment

	//exhaustive:ignore blank-line-before-assign

	l2 := map[E]int{A: 0}

	_, _, _ = l0, l1, l2

L0: //exhaustive:ignore label-line
	switch e {
	}

	//exhaustive:ignore before-label
L1:
	switch e {
	}

	switch e {
	case A: //exhaustive:ignore case-line
		switch e {
		}
	case B:
		//exhaustive:ignore case-body
		switch e {
		}
	default: //exhaustive:ignore default-line
		switch e {
		}
	}

	if true { //exhaustive:ignore if-line
		switch e {
		}
	}

	_ = 0 //exhaustive:ignore previous-statement-line
	switch e {
	}

	_ = 0
	//exhaustive:ignore after-previous-statement
	switch e {
	}

	goto L0
	goto L1
}

func g(e E) { //exhaustive:ignore func-line
	switch e {
	}
}

func h(e E) {
	switch e { //exhaustive:ignore switch-line
	}
	switch e {
	} //exhaustive:ignore after-switch
	switch e {
	}
}

type I interface{ i() }

type T1 struct{}

func (T1) i() {}

type T2 struct{}

func (T2) i() {}

func ts(x I) {
	//exhaustive:ignore type-switch-above
	switch x.(type) {
	}

	//exhaustive:ignore type-switch-blank-line

	switch x.(type) {
	}

	switch x.(type) { //exhaustive:ignore type-switch-line
	}

	_ = 0 //exhaustive:ignore type-switch-previous-statement-line
	switch x.(type) {
	}

	switch y := x.(type) {
	case T1: //exhaustive:ignore type-switch-case-line
		switch I(y).(type) {
		}
	}
}
