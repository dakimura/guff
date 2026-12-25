// Package builtins boxes each type below only by passing it to a builtin.
// go/ssa converts a builtin's arguments to the parameters of the signature
// go/types recorded for the call, so `append([]any{}, T{})` makes T's methods
// callable through an interface. The quiet types are never boxed.
package builtins

import (
	"net/http"
	"os/exec"
)

type doer interface{ Do(a, b string) }

type anys []any

func appendTo[S ~[]any](s S) S { return append(s, appendParam{}) }

// Handler hands the tainted value to whatever d holds.
func Handler(w http.ResponseWriter, r *http.Request) {
	// append boxes each element
	_ = append([]any{}, appendOne{})
	_ = append([]any{}, 1, appendSecond{})
	// a named slice type
	_ = append(anys{}, appendNamed{})
	// an interface with methods
	_ = append([]doer{}, appendIface{})
	// through a type parameter's slice
	_ = appendTo([]any{})
	// a pointer
	_ = append([]any{}, &appendPtr{})
	// the key of delete
	delete(map[any]int{}, deleteKey{})
	defer delete(map[any]int{}, deferDelete{})
	// the operand of panic
	if len(r.URL.Path) > 1 {
		panic(panicValue{})
	}
	if len(r.URL.Path) > 2 {
		panic(&panicPtr{})
	}
	defer panic(deferPanic{})
	// a spread slice is passed as it is
	_ = append([]quietSpread{}, []quietSpread{}...)
	// no interface involved
	_ = append([]quietAppend{}, quietAppend{})
	delete(map[quietDelete]int{}, quietDelete{})
	copy([]quietCopy{}, []quietCopy{{}})
	var d doer
	d.Do("", r.FormValue("arg"))
}

type appendOne struct{}

func (appendOne) Do(a, b string) { _ = exec.Command(a) }

type appendSecond struct{}

func (appendSecond) Do(a, b string) { _ = exec.Command(a) }

type appendNamed struct{}

func (appendNamed) Do(a, b string) { _ = exec.Command(a) }

type appendIface struct{}

func (appendIface) Do(a, b string) { _ = exec.Command(a) }

type appendParam struct{}

func (appendParam) Do(a, b string) { _ = exec.Command(a) }

type appendPtr struct{}

func (*appendPtr) Do(a, b string) { _ = exec.Command(a) }

type deleteKey struct{}

func (deleteKey) Do(a, b string) { _ = exec.Command(a) }

type deferDelete struct{}

func (deferDelete) Do(a, b string) { _ = exec.Command(a) }

type panicValue struct{}

func (panicValue) Do(a, b string) { _ = exec.Command(a) }

type panicPtr struct{}

func (*panicPtr) Do(a, b string) { _ = exec.Command(a) }

type deferPanic struct{}

func (deferPanic) Do(a, b string) { _ = exec.Command(a) }

type quietSpread struct{}

func (quietSpread) Do(a, b string) { _ = exec.Command(a) }

type quietAppend struct{}

func (quietAppend) Do(a, b string) { _ = exec.Command(a) }

type quietDelete struct{}

func (quietDelete) Do(a, b string) { _ = exec.Command(a) }

type quietCopy struct{}

func (quietCopy) Do(a, b string) { _ = exec.Command(a) }

// Bytes and Nils only have to build: a string spread into bytes, an untyped
// nil, untyped constants, and builtins that take no interface.
func Bytes(b []byte, m map[string]int, x uint8) ([]byte, []any, uint8) {
	b = append(b, "s"...)
	b = append(b, 'x', 1)
	copy(b, "t")
	delete(m, "k")
	clear(m)
	println(1, "a", nilErr())
	print(quietAppend{} == quietAppend{})
	return b, append([]any{}, nil, 1.5, nilErr()), min(1, x, max(2, x))
}

func nilErr() error { return nil }
