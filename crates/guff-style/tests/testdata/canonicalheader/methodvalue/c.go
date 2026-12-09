// Declarations go/parser gives an Obj.Decl that is not a method-value `:=`
// (range, type switch guard, select comm), and shapes the key's peel walks.
package methodvalue

import "net/http"

func rangeVar(fs []func(string) string) {
	for _, get := range fs {
		get("x-range")
	}
}

func typeSwitch(h http.Header, x any) {
	switch get := x.(type) {
	case func(string) string:
		get("x-typeswitch")
	}
}

func selectComm(ch chan func(string) string) {
	select {
	case get := <-ch:
		get("x-select")
	}
}

func typeParam[F func(string) string](h http.Header, f F) {
	h.Get(f("x-typeparam"))
}

func generic[T ~string](h http.Header, v T) {
	get := h.Get
	get(string(v))
	h.Get(string(T("x-generic")))
}

func labeled(h http.Header) {
L:
	get := h.Get
	get("x-labeled")
	goto L
}

func blank(h http.Header) {
	_, get := h.Get, h.Get
	get("x-blank")
}
