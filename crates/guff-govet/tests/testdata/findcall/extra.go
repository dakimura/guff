package main

import (
	"example.com/fc/b"
)

type T struct{}

func (T) println(s string) {}

type W struct{ println func(string) }

// Each shape findcall's switch distinguishes.
func shapes(t T, p *T, w W, f func() func(string)) {
	t.println("method")                // selector: reported
	p.println("pointer method")        // selector through a pointer: reported
	w.println("field of func type")    // selector naming a field: reported
	println(func() string { println("nested"); return "" }()) // two calls, two parens
	(println)("parenthesized")         // ParenExpr callee: not looked at
	f()("call result")                 // CallExpr callee: not looked at
	_ = b.Println[int]                 // not a call
	b.Println[int](1)                  // IndexExpr callee: not looked at
	var println3 = println
	println3("other name")
	defer println("deferred")
	go println("go statement")
	_ = []int{len("println")}
}

func local() {
	println := func(string) {} // shadowed by a local func value: still reported
	println("local")
}
