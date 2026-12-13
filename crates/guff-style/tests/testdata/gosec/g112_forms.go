package p

import (
	"net/http"
	. "net/http"
	"time"
)

// Literal timeouts: a constant integer <= 0 disables the timeout.

const zero = 0
const negDur = -time.Second

func litZero() *http.Server       { return &http.Server{ReadHeaderTimeout: 0} }
func litNeg() *http.Server        { return &http.Server{ReadHeaderTimeout: -1} }
func litNegDur() *http.Server     { return &http.Server{ReadTimeout: negDur} }
func litNamedZero() *http.Server  { return &http.Server{ReadTimeout: zero} }
func litConvZero() *http.Server   { return &http.Server{ReadTimeout: time.Duration(0)} }
func litMulZero() *http.Server    { return &http.Server{ReadTimeout: 0 * time.Second} }
func litParenZero() *http.Server  { return &http.Server{ReadTimeout: (0)} }
func litSecond() *http.Server     { return &http.Server{ReadTimeout: time.Second} }
func litOne() *http.Server        { return &http.Server{ReadHeaderTimeout: 1} }
func litFloatZero() *http.Server  { return &http.Server{ReadHeaderTimeout: 0.0} }
func litFloatWhole() *http.Server { return &http.Server{ReadHeaderTimeout: 2.0} }
func litBothZero() *http.Server   { return &http.Server{ReadHeaderTimeout: 0, ReadTimeout: -5} }
func litZeroThenOk() *http.Server {
	return &http.Server{ReadTimeout: 0, ReadHeaderTimeout: time.Minute}
}
func litWriteOnly() *http.Server { return &http.Server{WriteTimeout: time.Second} }
func litNonConst(d time.Duration) *http.Server {
	return &http.Server{ReadHeaderTimeout: d}
}
func litNonConstNeg(d time.Duration) *http.Server {
	return &http.Server{ReadHeaderTimeout: -d}
}

// Literal types.

type alias = http.Server
type named http.Server

func litAlias() *alias     { return &alias{} }
func litNamed() *named     { return &named{} }
func litDot() *Server      { return &Server{} }
func litValue() http.Server { return http.Server{} }
func litSlice() []*http.Server {
	return []*http.Server{{}, {ReadTimeout: 0}, {ReadTimeout: time.Second}}
}
func litSliceVal() []http.Server { return []http.Server{{}, {ReadTimeout: 1}} }
func litMap() map[string]http.Server {
	return map[string]http.Server{"a": {}}
}

// Bindings and later assignments.

func bindDefine() {
	srv := &http.Server{}
	srv.ReadHeaderTimeout = time.Second
	_ = srv
}

func bindVar() {
	var srv = &http.Server{}
	srv.ReadTimeout = time.Second
	_ = srv
}

func bindVarTyped() {
	var srv *http.Server = &http.Server{}
	srv.ReadTimeout = time.Second
	_ = srv
}

func bindParen() {
	srv := (&http.Server{})
	srv.ReadTimeout = time.Second
	_ = srv
}

func bindAddrParen() {
	srv := &(http.Server{})
	srv.ReadTimeout = time.Second
	_ = srv
}

func bindAssign() {
	var srv *http.Server
	srv = &http.Server{}
	srv.ReadTimeout = time.Second
	_ = srv
}

func assignBefore() {
	var srv *http.Server
	srv = new(http.Server)
	srv.ReadTimeout = time.Second
	srv = &http.Server{}
	_ = srv
}

func assignZeroLater() {
	srv := &http.Server{}
	srv.ReadTimeout = zero
	_ = srv
}

func assignNegLater() {
	srv := &http.Server{}
	srv.ReadHeaderTimeout = -1 * time.Second
	_ = srv
}

func assignNonConstLater(d time.Duration) {
	srv := &http.Server{}
	srv.ReadHeaderTimeout = d
	_ = srv
}

func assignTupleZero() {
	srv := &http.Server{}
	var x int
	srv.ReadTimeout, x = 0, 1
	_, _ = srv, x
}

func assignTupleOk() {
	srv := &http.Server{}
	var x int
	srv.ReadTimeout, x = time.Second, 1
	_, _ = srv, x
}

func durs() (time.Duration, int) { return 0, 0 }

func assignTupleCall() {
	srv := &http.Server{}
	var x int
	srv.ReadTimeout, x = durs()
	_, _ = srv, x
}

func assignOp() {
	srv := &http.Server{}
	srv.ReadTimeout += 0
	_ = srv
}

func assignParenLhs() {
	srv := &http.Server{}
	(srv.ReadTimeout) = time.Second
	_ = srv
}

func assignParenX() {
	srv := &http.Server{}
	(srv).ReadTimeout = time.Second
	_ = srv
}

func assignDeref() {
	srv := &http.Server{}
	(*srv).ReadTimeout = time.Second
	_ = srv
}

func assignOtherVar() {
	srv := &http.Server{}
	other := &http.Server{ReadTimeout: time.Second}
	other.ReadTimeout = time.Second
	_, _ = srv, other
}

func assignInClosure() {
	srv := &http.Server{}
	func() { srv.ReadTimeout = time.Second }()
	_ = srv
}

func assignWriteLater() {
	srv := &http.Server{}
	srv.WriteTimeout = time.Second
	_ = srv
}

func multiDefine() {
	a, b := &http.Server{}, &http.Server{}
	b.ReadTimeout = time.Second
	_, _ = a, b
}

func multiVar() {
	var a, b = http.Server{}, http.Server{}
	a.ReadTimeout = time.Second
	_, _ = a, b
}

func pair() (*http.Server, int) { return &http.Server{}, 0 }

func tupleDefine() {
	srv, n := pair()
	srv.ReadTimeout = time.Second
	_, _ = srv, n
}

func blankBind() {
	_ = &http.Server{}
}

// Same name, different object: the later assignment is to another variable.

func shadowA() {
	srv := &http.Server{}
	_ = srv
}

func shadowB() {
	srv := &http.Server{}
	srv.ReadTimeout = time.Second
	_ = srv
}

func shadowInner() {
	srv := &http.Server{}
	{
		srv := &http.Server{ReadTimeout: time.Second}
		srv.ReadTimeout = time.Second
		_ = srv
	}
	_ = srv
}

func reassignedAfter() {
	srv := &http.Server{}
	srv = &http.Server{}
	srv.ReadTimeout = time.Second
	_ = srv
}

// Struct fields are tracked by the field object, shared by every instance.

type holder struct {
	srv  *http.Server
	val  http.Server
	srvs []*http.Server
}

func fieldShared(a, b *holder) {
	a.srv = &http.Server{}
	b.srv.ReadTimeout = time.Second
}

func fieldValue(a *holder) {
	a.val = http.Server{}
	a.val.ReadHeaderTimeout = time.Second
}

func fieldBefore(a *holder) {
	a.srv.ReadTimeout = time.Second
	a.srv = &http.Server{}
}

func fieldIndex(a *holder) {
	a.srvs[0] = &http.Server{}
	a.srvs[0].ReadTimeout = time.Second
}

func fieldNested(a struct{ h holder }) {
	a.h.srv = &http.Server{}
	a.h.srv.ReadTimeout = time.Second
}

func fieldComposite() *holder {
	h := &holder{srv: &http.Server{}}
	h.srv.ReadTimeout = time.Second
	return h
}

// Package-level variables: the later assignment can be in another function.

var global = &http.Server{}

func setGlobal() { global.ReadTimeout = time.Second }

var global2 = &http.Server{}

func setGlobal2Zero() { global2.ReadTimeout = 0 }

// The later assignment can come in a function declared after the literal.

func earlyLit() *http.Server {
	srv := &http.Server{}
	return srv
}

// A named pointer type is looked through by its underlying pointer.

type srvPtr *http.Server

func namedPtr() {
	var srv srvPtr = &http.Server{}
	srv.ReadTimeout = time.Second
	_ = srv
}

func namedStruct() {
	var srv = &named{}
	srv.ReadTimeout = time.Second
	_ = srv
}

// The bound object's type is checked by its type string: an alias variable
// type is not net/http.Server, an alias to a pointer is looked through.

func aliasVar() {
	var srv *alias = &http.Server{}
	srv.ReadTimeout = time.Second
	_ = srv
}

type aliasPtr = *http.Server

func aliasPtrVar() {
	var srv aliasPtr = &http.Server{}
	srv.ReadTimeout = time.Second
	_ = srv
}

// A field of a generic struct is one object across methods.

type genHolder[T any] struct {
	srv *http.Server
	x   T
}

func (h *genHolder[T]) init() { h.srv = &http.Server{} }

func (h *genHolder[T]) tune() { h.srv.ReadTimeout = time.Second }

func useGen() { var h genHolder[int]; h.init(); h.tune() }
