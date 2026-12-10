//go:build go1.26

package extra

// x/tools v0.53 (go.dev/issue/82954): errorsastype and reflecttypefor do not
// report when the type they would write out mentions a cgo-generated name
// (_Ctype_*, _Cfunc_*) anywhere TypeString would print it. A named or alias
// type answers by its own name and type arguments, never by what it stands
// for. Each "nope" below has a reported twin without the cgo name.

import (
	"errors"
	"reflect"
)

type _Ctype_int int

type plainErr struct{}

func (*plainErr) Error() string { return "" }

// go/types rejects methods declared on a _Ctype_ type, so these get their
// Error method by embedding.
type _Ctype_struct_e struct{ plainErr }

type _Cfunc_err struct{ error }

type wrapsCErr _Ctype_struct_e

type aliasOfCErr = _Ctype_struct_e

type _Ctype_alias = plainErr

type G[T any] struct{ x T }

func (*G[T]) Error() string { return "" }

type G2[K comparable, V any] struct {
	k K
	v V
}

func (G2[K, V]) Error() string { return "" }

type myInt _Ctype_int

type aliasOfCInt = _Ctype_int

func errorsAs(err error) {
	{
		var target *_Ctype_struct_e
		if errors.As(err, &target) { // nope: pointer to a cgo type
			print(target)
		}
	}
	{
		var target _Cfunc_err
		if errors.As(err, &target) { // nope: _Cfunc_ prefix
			_ = target
		}
	}
	{
		var target *plainErr
		if errors.As(err, &target) { // want: control
			print(target)
		}
	}
	{
		var target *wrapsCErr
		if errors.As(err, &target) { // want: named type over a cgo type
			print(target)
		}
	}
	{
		var target *aliasOfCErr
		if errors.As(err, &target) { // want: alias name is printed
			print(target)
		}
	}
	{
		var target *_Ctype_alias
		if errors.As(err, &target) { // nope: alias with a cgo name
			print(target)
		}
	}
	{
		var target *G[_Ctype_int]
		if errors.As(err, &target) { // nope: cgo type argument
			print(target)
		}
	}
	{
		var target *G[map[string][]_Ctype_int]
		if errors.As(err, &target) { // nope: cgo type deep in a type argument
			print(target)
		}
	}
	{
		var target *G[chan _Ctype_int]
		if errors.As(err, &target) { // nope: cgo type in a chan
			print(target)
		}
	}
	{
		var target *G[<-chan []_Ctype_int]
		if errors.As(err, &target) { // nope: cgo type in a receive-only chan
			print(target)
		}
	}
	{
		var target *G[chan int]
		if errors.As(err, &target) { // want: chan type argument
			print(target)
		}
	}
	{
		var target *G[chan<- int]
		if errors.As(err, &target) { // want: send-only chan
			print(target)
		}
	}
	{
		var target *G[<-chan int]
		if errors.As(err, &target) { // want: receive-only chan
			print(target)
		}
	}
	{
		var target *G[chan (<-chan int)]
		if errors.As(err, &target) { // want: go/types keeps the parentheses
			print(target)
		}
	}
	{
		var target *G[int]
		if !errors.As(err, &target) { // want: control
			print(target)
		}
	}
	{
		var target *G[myInt]
		if errors.As(err, &target) { // want: named type over a cgo type
			print(target)
		}
	}
	{
		var target G2[string, []int]
		if errors.As(err, &target) { // want: two type arguments
			_ = target
		}
	}
	{
		var target G2[_Ctype_int, int]
		if errors.As(err, &target) { // nope: cgo first type argument
			_ = target
		}
	}
	{
		var target *G[map[string][]error]
		if errors.As(err, &target) { // want: composite type argument
			print(target)
		}
	}
	{
		var target *G[[2]int]
		if errors.As(err, &target) { // want: array type argument
			print(target)
		}
	}
}

var (
	_ = reflect.TypeOf(_Ctype_int(0))                       // nope
	_ = reflect.TypeOf(myInt(0))                            // want
	_ = reflect.TypeOf(aliasOfCInt(0))                      // want: alias name is printed
	_ = reflect.TypeOf((*_Ctype_int)(nil))                  // nope: pointer
	_ = reflect.TypeOf((*myInt)(nil))                       // want
	_ = reflect.TypeOf((*_Ctype_int)(nil)).Elem()           // nope: Elem
	_ = reflect.TypeOf((*myInt)(nil)).Elem()                // want
	_ = reflect.TypeOf((*[]_Ctype_int)(nil)).Elem()         // nope: Elem is a slice of cgo
	_ = reflect.TypeOf([]_Ctype_int(nil))                   // nope: slice
	_ = reflect.TypeOf([2]_Ctype_int{})                     // nope: array
	_ = reflect.TypeOf([2]int{})                            // want
	_ = reflect.TypeOf(map[string]_Ctype_int(nil))          // nope: map value
	_ = reflect.TypeOf(map[_Ctype_int]string(nil))          // nope: map key
	_ = reflect.TypeOf(map[int]string(nil))                 // want
	_ = reflect.TypeOf((chan _Ctype_int)(nil))              // nope: chan
	_ = reflect.TypeOf((func(_Ctype_int))(nil))             // nope: param
	_ = reflect.TypeOf((func() _Ctype_int)(nil))            // nope: result
	_ = reflect.TypeOf((func(int) string)(nil))             // nope upstream too (func type), no cgo name
	_ = reflect.TypeOf(G[_Ctype_int]{})                     // nope: type argument
	_ = reflect.TypeOf(G[int]{})                            // want
	_ = reflect.TypeOf((*map[string]_Ctype_int)(nil)).Elem() // nope
	_ = reflect.TypeOf((*map[string]int)(nil)).Elem()       // want
	_ = reflect.TypeOf(_Cfunc_err{})                        // nope: _Cfunc_ prefix
	_ = reflect.TypeOf(plainErr{})                          // want
)
