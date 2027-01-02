// Types and constants declared in the function literal that initializes a
// package variable. The variable owns them.
package decls

// a variable in use: what is declared inside is a finding of its own

var a1 = func() int {
	type gone struct{ x int }
	type kept struct{ x, y int }
	const dead = 1
	const live = 2
	return live + kept{}.x
}

func UseA1() int { return a1() }

// nothing uses the variable, which is the only finding

var a2 = func() int {
	type gone struct{ x int }
	const dead = 1
	return 0
}

// the blank identifier and an exported name

var _ = func() int {
	type gone int
	const dead = 1
	return 0
}

var A3 = func() int {
	type gone int
	const dead = 1
	return 0
}

var A4 = func() int {
	type gone int
	return 0
}()

// an exported name inside a function is not exported

var A5 = func() {
	type Gone struct{ Field int }
	const Dead = 1
}

// aliases, generic types, interfaces, types over types

type base5 struct{ q int }

var A6 = func() {
	type alias = base5
	type list[P any] []P
	type face interface{ m() }
	type over base5
	type fn func(base5)
}

// the types and functions only a dead declaration mentions go with it

type leaf7 struct{ z int }

const size7 = 3

func help7() int { return 1 }

var A7 = func() {
	type gone struct{ l leaf7 }
	type arr [size7]int
	const dead = size7
}

var a7 = func() int { return help7() }

// constants: adjacent specs are one group, a blank line starts another

var A8 = func() int {
	const (
		one = iota
		two
		three

		four
		five
	)
	const (
		six = 1
		// a comment

		seven = 2
	)
	const x, y = 1, 2
	const (
		_     = iota
		eight
	)
	return two + six + x
}

// nested literals, blocks, statements

var A9 = func() func() {
	type outer int
	if x := 1; x > 0 {
		type inIf int
	}
	for {
		type inFor int
		break
	}
	switch {
	case true:
		const inCase = 1
	}
	select {
	default:
		type inComm int
	}
label:
	for range 3 {
		const inLabel = 1
		continue label
	}
	go func() { type inGo int }()
	defer func() { const inDefer = 1 }()
	return func() {
		type inner int
		var _ = func() { type innermost int }
		var f = func() { type inVar int }
		f()
	}
}

// inside other expressions

type pair10 struct{ f, g func() }

func call10(...func()) int { return 0 }

var A10 = map[string]func(){
	"a": func() { type inMap int },
}

var A11 = []pair10{{f: func() { type keyed int }}, {func() { type first int }, func() { const second = 1 }}}

var A12 = call10(func() { type arg0 int }, func() { type arg1 int })

var A13 = struct{ f func() }{func() { type inAnon int }}.f

// recursion: a type that only mentions itself

var A14 = func() {
	type self struct{ next *self }
	type ping struct{ p *int }
	type pong []ping
}

// variables inside are never reported

var A15 = func() {
	var v int
	_ = v
	var w = 1
	_ = w
}

func f(dead func()) {
	dead()
}

var _ = f
