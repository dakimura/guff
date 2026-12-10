package extra

// x/tools v0.53 rangeint (go.dev/issue/77161): for a pre-existing index
// (`for i = 0; …`) every use of i, wherever it is, is checked for
// (a) a position after the loop, (b) an assignment or address-of outside
// the loop, (c) an enclosing func literal that starts after i's declaration.
// One loop per line: uniq-by-line would fold two reports on one line.

func closureBefore() int {
	var i int
	f := func() int { return i }
	for i = 0; i < 10; i++ { // nope: (c) closure before the loop
	}
	return f()
}

func closureInBody() int {
	var i int
	var f func() int
	for i = 0; i < 10; i++ { // nope: (c) closure in the body
		f = func() int { return i }
	}
	return f()
}

func closureAfter() func() int {
	var i int
	for i = 0; i < 10; i++ { // nope: (a) and (c) closure after the loop
	}
	return func() int { return i }
}

func deferBefore() {
	var i int
	defer func() { println(i) }()
	for i = 0; i < 10; i++ { // nope: (c) deferred closure before the loop
	}
}

func addrBefore() int {
	var i int
	p := &i
	for i = 0; i < 10; i++ { // nope: (b) address taken before the loop
	}
	return *p
}

func assignBefore() {
	var i int
	i = 5
	println(i)
	for i = 0; i < 10; i++ { // nope: (b) assigned before the loop
		println(i)
	}
}

func incBefore() {
	var i int
	i++
	for i = 0; i < 10; i++ { // nope: (b) incremented before the loop
		println(i)
	}
}

func readBefore() {
	var i int
	println(i)
	for i = 0; i < 10; i++ { // want: a plain read before the loop is fine
		println(i)
	}
}

func usedAfterBlock() {
	var i int
	if true {
		for i = 0; i < 10; i++ { // nope: (a) used after the enclosing block
		}
	}
	println(i)
}

func usedAfterNestedBlock(b bool) {
	var i int
	for b {
		if b {
			for i = 0; i < 10; i++ { // nope: (a) used two blocks out
			}
		}
		b = false
	}
	println(i)
}

func twoLoops() {
	var i int
	for i = 0; i < 10; i++ { // nope: (a) the second loop uses i after this one
		println(i)
	}
	for i = 0; i < 20; i++ { // nope: (b) the first loop assigns i outside this one
		println(i)
	}
}

func paramIndex(i int) {
	for i = 0; i < 10; i++ { // want: a parameter is an ordinary local
		println(i)
	}
}

func paramCaptured(i int) func() int {
	f := func() int { return i }
	for i = 0; i < 10; i++ { // nope: (c) a parameter captured by a closure
	}
	return f
}

func loopInsideClosure() {
	var i int
	func() {
		for i = 0; i < 10; i++ { // nope: (c) the loop itself is in a later closure
			println(i)
		}
	}()
}

func declaredInsideClosure() {
	func() {
		var i int
		for i = 0; i < 10; i++ { // want: the closure starts before i
			println(i)
		}
	}()
}

func closureBeforeDecl() {
	f := func() {
		i := 3
		println(i)
	}
	var i int
	for i = 0; i < 10; i++ { // want: the earlier closure's i is another variable
		println(i)
	}
	f()
}

func shadowAfter() {
	var i int
	for i = 0; i < 10; i++ { // want: the i after the loop is another variable
		println(i)
	}
	{
		i := "x"
		println(i)
	}
}

func defineCaptured() func() int {
	var f func() int
	for i := 0; i < 10; i++ { // want: := makes a per-iteration variable
		f = func() int { return i }
	}
	return f
}

func defineCapturedUnused() {
	var f func()
	for i := 0; i < 10; i++ { // want: := with a closure that ignores i
		f = func() {}
	}
	f()
}

func addrInBody() {
	var i int
	var p *int
	for i = 0; i < 10; i++ { // nope: address taken in the body (pre-existing rule)
		p = &i
	}
	println(*p)
}

func labeled() {
	var i int
outer:
	for i = 0; i < 10; i++ { // nope: (a) used after the labeled loop
		if i == 3 {
			break outer
		}
	}
	println(i)
}

func labeledClean() {
	var i int
outer:
	for i = 0; i < 10; i++ { // want: labeled, nothing after it
		if i == 3 {
			continue outer
		}
	}
}

func usedInCondOnly(n int) {
	var i int
	for i = 0; i < n; i++ { // want: i only in the loop header
	}
}

// x/tools v0.53 hasCgoType (go.dev/issue/82954): skip only when the fix
// would have to write a conversion naming a _Ctype_/_Cfunc_ type.

type _Ctype_long int64

type cAlias = _Ctype_long

type _Cfunc_n uint8

const typedLimit _Ctype_long = 10

func cgoTypedConst() {
	for i := _Ctype_long(0); i < typedLimit; i++ { // want: same type, no conversion
		println(i)
	}
}

func cgoUntypedDefine() {
	for i := _Ctype_long(0); i < 10; i++ { // nope: would write _Ctype_long(10)
		println(i)
	}
}

func cgoAlias() {
	for i := cAlias(0); i < 10; i++ { // want: TypeString names the alias, cAlias(10)
		println(i)
	}
}

func cgoFuncPrefix() {
	var i _Cfunc_n
	for i = 0; i < 1e2; i++ { // nope: would write _Cfunc_n(1e2)
		println(i)
	}
}

func cgoVarLimit(n _Ctype_long) {
	for i := _Ctype_long(0); i < n; i++ { // want: a variable limit needs no conversion
		println(i)
	}
}
