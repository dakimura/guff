package noreturn

import (
	"fmt"
	"log"
	"os"
	"runtime"
)

// Functions that never return, as gosec's `ctrlflow` proves it.

func fail() { panic("out of range") }

func fail2() { fail() }

func pingFail(n int) {
	if n > 0 {
		pongFail(n - 1)
	}
	panic(n)
}

func pongFail(n int) {
	pingFail(n)
}

func forever() {
	for {
	}
}

func block() { select {} }

func gotoFail(x int) {
	goto end
end:
	panic(x)
}

func bothFail(x int) {
	switch x {
	case 1:
		fail()
	default:
		panic(x)
	}
}

func failValue() int { panic("no value") }

func failPair() (int, error) { panic("no pair") }

func dieT[T any](v T) { panic(fmt.Sprint(v)) }

type checker struct{}

func (checker) die()     { panic("die") }
func (*checker) diePtr() { panic("die") }

type embeds struct{ checker }

type box[T any] struct{ v T }

func (b box[T]) die() { panic(b.v) }

func (b *box[T]) diePtr() { b.die() }

func (b box[T]) dieExpr() { box[T].die(b) }

type embedsBox struct{ box[int] }

type boxAlias = box[string]

func (checker) dieM[T any](v T) { panic(v) }

func (b box[T]) dieM[U any](u U) { panic(u) }

func genericFail[T any](v T) { box[T]{v}.die() }

func boxFail() { box[int]{}.die() }

// Functions that may return, there.

func maybe(x int) {
	if x < 0 {
		panic(x)
	}
}

func recovers() {
	defer func() { _ = recover() }()
	panic("recovered")
}

func gotoReturn(x int) {
	if x > 0 {
		goto end
	}
	panic(x)
end:
	return
}

func parenPanic() { (panic)("paren") }

func exits()  { os.Exit(1) }
func logs()   { log.Fatal("x") }
func goexit() { runtime.Goexit() }

func selfLoop() { selfLoop() }

func mutualA() { mutualB() }
func mutualB() { mutualA() }

type dier interface{ die() }

var failVar = fail

func shadow() {
	panic := func(string) {}
	panic("returns")
}
