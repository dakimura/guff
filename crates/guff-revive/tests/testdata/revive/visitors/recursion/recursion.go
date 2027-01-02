// Package recursion holds unconditional-recursion's shapes.
package recursion

import (
	"flag"
	"log"
	"os"
	"syscall"
)

type r struct{ in *r }

func use(...any) {}

func plain()                 { plain() }
func inArg() int             { use(inArg()); return 1 }
func inBinary() int          { return 1 + inBinary() }
func inIndex() []int         { return []int{inIndex()[0]} }
func inComposite() int       { return []int{inComposite()}[0] }
func inVar() int             { var x = inVar(); return x }
func inParen()               { (inParen)() }
func inDefer()               { defer inDefer() }
func inLabeled() {
l:
	inLabeled()
	goto l
}
func inBlock()               { { inBlock() } }
func inSend(c chan int) int  { c <- inSend(c); return 0 }
func inCalled()              { func() { inCalled() }() }
func inLit()                 { _ = func() { inLit() } }
func inGo()                  { go inGo() }
func inGoLit()               { go func() { inGoLit() }() }
func inGoArg() int           { go use(inGoArg()); return 0 }
func inCondition() bool {
	if inCondition() {
	}
	return true
}
func inForever() {
	for {
		inForever()
	}
}
func inForBody(n int) {
	for i := 0; i < n; i++ {
		inForBody(n)
	}
}
func inRange(n int) {
	for range n {
		inRange(n)
	}
}

func afterReturn(a bool) {
	if a {
		return
	}
	afterReturn(a)
}
func afterElse(a bool) {
	if a {
	} else {
		return
	}
	afterElse(a)
}
func afterBreak(a bool) {
	switch {
	case a:
		break
	}
	afterBreak(a)
}
func afterGoto(a bool) {
	if a {
		goto end
	}
	afterGoto(a)
end:
}
func afterPanic(a bool) {
	if a {
		panic("x")
	}
	afterPanic(a)
}
func afterPanicArg(a bool) {
	if a {
		use(func() { panic("x") })
	}
	afterPanicArg(a)
}
func afterExit(a bool) {
	switch a {
	case true:
		os.Exit(1)
	}
	afterExit(a)
}
func afterSyscall(a bool) {
	for range 3 {
		syscall.Exit(1)
	}
	afterSyscall(a)
}
func afterFatal(a bool) {
	if a {
		log.Fatal("x")
	}
	afterFatal(a)
}
func afterParse(a bool) {
	if a {
		flag.Parse()
	}
	afterParse(a)
}
func afterFor(n int) {
	for i := 0; i < n; i++ {
		return
	}
	afterFor(n)
}
func afterNested(a bool) {
	for {
		if a {
			return
		}
		break
	}
	afterNested(a)
}

func (x *r) method()         { x.method() }
func (x *r) deep()           { x.in.deep() }
func (x *r) other(y *r)      { y.other(x) }
func (*r) unnamed()          { unnamed() }
func unnamed()               {}
func (_ *r) blank()          {}
