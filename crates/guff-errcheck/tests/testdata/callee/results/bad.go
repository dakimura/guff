// Package results varies the static type of the discarded result.
//
// `errorsByArg` switches on the type as recorded and knows *types.Named and
// *types.Pointer; everything else — an alias included — is not an error.
package results

import "example.com/errcheckcallee/dep"

type failure struct{}

func (failure) Error() string { return "" }

type ptrFailure struct{}

func (*ptrFailure) Error() string { return "" }

type (
	aliasErr     = error
	aliasFailure = failure
	aliasPtr     = *ptrFailure
	wider        interface {
		error
		Code() int
	}
)

func named() failure                       { return failure{} }
func valueOnly() ptrFailure                { return ptrFailure{} }
func pointer() *ptrFailure                 { return nil }
func pointer2() *failure                   { return nil }
func wide() wider                          { return nil }
func alias() aliasErr                      { return nil }
func alias2() aliasFailure                 { return failure{} }
func alias3() aliasPtr                     { return nil }
func pointerToAlias() *aliasFailure        { return nil }
func literal() interface{ Error() string } { return nil }
func embedded() struct{ error }            { return struct{ error }{} }
func pair() (int, aliasErr)                { return 0, nil }
func pair2() (aliasErr, error)             { return nil, nil }
func param[T error]() T                    { panic(0) }
func same[T error]() T                     { return param[T]() }

func Calls() {
	named()
	valueOnly()
	pointer()
	pointer2()
	wide()
	alias()
	alias2()
	alias3()
	pointerToAlias()
	literal()
	embedded()
	pair()
	pair2()
	param[error]()
	param[aliasErr]()
	param[failure]()
	param[interface{ Error() string }]()
}

func Generic[T error]() {
	param[T]()
	_ = param[T]()
}

func Blank() {
	_ = alias()
	_ = literal()
	_, _ = pair()
	_, _ = pair2()
	_ = new(ptrFailure)
	_ = failure{}
	_, _ = alias(), named()
}

func Chans(a chan aliasErr, l chan interface{ Error() string }, f <-chan failure) {
	<-a
	<-l
	<-f
	_ = <-a
}

func Yields(a func(func(aliasErr) bool), l func(func(interface{ Error() string }) bool)) {
	for range a {
	}
	for range l {
	}
}

func Recovers() {
	defer recover()
	recover()
	(recover)()
	defer (recover)()
	_ = recover()
	_ = (recover)()
}

func Shadowed(recover func() int) {
	recover()
	_ = recover()
}

type hasRecover struct{}

func (hasRecover) recover() int { return 0 }

func Method(h hasRecover) { h.recover(); _ = dep.Hook }
