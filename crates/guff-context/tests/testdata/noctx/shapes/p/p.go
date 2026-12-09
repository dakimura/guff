// Package p pins how noctx's SSA walk (StaticCallee of every call instruction
// in buildssa's SrcFuncs) differs from matching call expressions in the AST.
// The expected findings are in compat/golden/cases/noctx-upstream.
package p

import (
	"log"
	"net/http"
	"os/exec"
)

// A package-level variable is loaded from a global: not a static callee.
var pkgGet = http.Get

// defer / go are reported at the keyword (Defer.Pos / Go.Pos), not at `(`.
func deferGo(url string) {
	defer http.Get(url)
	go http.Get(url)
	defer exec.Command("x")
}

// SSA builds no instruction for unreachable code.
func unreachable(url string) {
	return
	http.Get(url)
}

// A local function value is lifted: the call is static to whatever value
// reaches it — Head here, not Get. Through a φ it is not static at all.
func reassign(url string, b bool) {
	f := http.Get
	f = http.Head
	f(url)
	g := http.Get
	if b {
		g = http.Head
	}
	g(url)
}

// Captured by a closure: a free variable inside, an Alloc outside.
func captured(url string) {
	f := http.Get
	func() { f(url) }()
	f(url)
}

func capturedMod(url string) {
	f := http.Get
	func() { f = http.Head }()
	f(url)
}

// A method expression calls the method (or its $thunk) statically, and so
// does one held in a local.
func methodExpr(url string) {
	cli := &http.Client{}
	(*http.Client).Get(cli, url)
	h := (*http.Client).Head
	h(cli, url)
	var c2 http.Client
	c2.Get(url)
}

func pkgVar(url string) {
	pkgGet(url)
}

// Address taken: never lifted.
func addr(url string) {
	f := http.Get
	p := &f
	_ = p
	f(url)
}

// A φ of two identical values is still a φ.
func samePhi(url string, b bool) {
	g := http.Get
	if b {
		g = http.Get
	}
	g(url)
}

func paren(url string) {
	(http.Get)(url)
	((http.Head))(url)
}

func iife(url string) {
	func(u string) { http.Get(u) }(url)
}

func panicAfter(url string) {
	panic("x")
	http.Get(url)
}

func loopForever(url string) {
	for {
	}
	http.Get(url)
}

type embed struct {
	http.Client
	*exec.Cmd
}

// Promoted methods are the embedded type's methods; a promoted method value
// held in a local goes through its $bound wrapper.
func embedded(url string, e embed, pe *embed) {
	e.Get(url)
	pe.Head(url)
	g := e.Post
	g(url, "", nil)
}

// log.Fatal cannot return (ctrlflow's NoReturn), so what follows is dead.
func afterExit(url string) {
	log.Fatal("x")
	http.Get(url)
}

func generic[T any](url string) {
	http.Get(url)
	func() {
		http.Head(url)
	}()
}

func rangeFunc(url string) {
	for range func(yield func() bool) { http.Get(url) } {
		http.Head(url)
	}
}
