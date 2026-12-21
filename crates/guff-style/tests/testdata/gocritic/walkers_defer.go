package gocritic

import "sync"

type deferRunner struct{ run func() }

func deferClose()                      {}
func deferUse(int, func()) int         { return 0 }
func deferMake(func()) func()          { return func() {} }
func deferItems(f func() []int) []int  { return f() }
func deferPred(f func() bool) bool     { return f() }
func deferTwo() (func(), func())       { return func() {}, func() {} }
func deferBox(r deferRunner) *sync.Map { r.run(); return nil }

// A literal in a package variable is not in a function declaration.
var deferPackageVar = func() {
	for {
		defer deferClose()
	}
}

func deferPlainLoops(xs []int) {
	for {
		defer deferClose() // for
		break
	}
	for range xs {
		defer deferClose() // range
	}
	for i := 0; i < 3; i++ {
		defer func() { deferClose() }() // for with clauses, literal call
	}
	defer deferClose()
}

func deferLabels(xs []int) {
outer:
	for range xs {
		for range xs {
			defer deferClose() // labeled, nested
			continue outer
		}
	}
	for range xs {
	inner:
		defer deferClose() // labeled defer
		if len(xs) == 0 {
			goto inner
		}
	}
block:
	{
		for range xs {
			defer deferClose() // labeled block
		}
	}
	if len(xs) > 9 {
		goto block
	}
}

func deferNestedStatements(xs []int, ch chan int, v any) {
	for range xs {
		if len(xs) > 1 {
			defer deferClose() // if
		} else if len(xs) > 2 {
			defer deferClose() // else if
		} else {
			defer deferClose() // else
		}
		switch {
		case len(xs) > 3:
			defer deferClose() // switch
		default:
			{
				defer deferClose() // block in default
			}
		}
		switch v.(type) {
		case int:
			defer deferClose() // type switch
		}
		select {
		case <-ch:
			defer deferClose() // select
		default:
		}
	}
	switch {
	case len(xs) > 4:
		for range xs {
			defer deferClose() // loop in a case
		}
	}
}

func deferLiterals(xs []int, m *sync.Mutex) func() {
	for range xs {
		func() {
			defer deferClose() // a literal resets the loop
		}()
		go func() {
			defer deferClose() // likewise
		}()
		_ = deferUse(1, func() {
			defer deferClose() // likewise
			for range xs {
				defer deferClose() // argument literal inside a loop
			}
		})
	}
	defer func() {
		for range xs {
			defer deferClose() // deferred literal
		}
	}()
	go func() {
		for range xs {
			defer deferClose() // go literal
		}
	}()
	f := func() {
		for range xs {
			defer deferClose() // assigned literal
		}
	}
	f()
	deferUse(2, func() {
		for range xs {
			defer deferClose() // call argument
		}
	})
	var g = func() {
		for range xs {
			defer deferClose() // var declaration
		}
	}
	g()
	r := deferRunner{run: func() {
		for range xs {
			defer deferClose() // composite literal
		}
	}}
	r.run()
	(func() {
		for range xs {
			defer deferClose() // parenthesized literal
		}
	})()
	defer deferMake(func() {
		for range xs {
			defer deferClose() // argument of a deferred call
		}
	})()
	return func() {
		for range xs {
			defer deferClose() // returned literal
		}
	}
}

func deferInHeaders(xs []int) {
	for range deferItems(func() []int {
		defer deferClose() // range operand, literal resets
		for range xs {
			defer deferClose() // loop in the range operand
		}
		return xs
	}) {
		defer deferClose() // body
	}
	for ok := deferPred(func() bool {
		for range xs {
			defer deferClose() // loop in the init
		}
		return true
	}); ok; ok = false {
		_ = ok
	}
	if deferPred(func() bool {
		for range xs {
			defer deferClose() // loop in an if condition
		}
		return true
	}) {
		return
	}
	switch deferUse(3, func() {
		for range xs {
			defer deferClose() // loop in a switch tag
		}
	}) {
	}
	for range xs {
		defer deferMake(func() { // reported once
			defer deferClose()
			for range xs {
				defer deferClose() // loop below a reported defer
			}
		})()
	}
}
