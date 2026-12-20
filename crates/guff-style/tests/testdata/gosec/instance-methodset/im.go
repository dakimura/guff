// Package im: gosec's taint call graph is ssautil.AllFunctions. A generic
// instance reached as a runtime type contributes its method set, and each
// method of an instance is an instantiation wrapper whose body calls the
// generic method — so what that method calls is a node too, and its log sink
// a G706 finding. go/types expands an instance's methods on demand, also for
// an instance that is only a field type or is boxed straight into any; only
// shape 10 (never boxed) stays silent, upstream and here.
package im

import (
	"log"
	"net/http"
)

// 1. instance only as a field type of a boxed struct, value-receiver method with a sink
type w1[T any] struct{}

type s_one struct{}

func (s_one) sink(id string) { log.Printf("one %s", id) }

func (w1[T]) Handle(w http.ResponseWriter, r *http.Request) { s_one{}.sink(r.URL.Path) }

type box1 struct{ in w1[int] }

func Reg1() any { return box1{} }

// 2. pointer-receiver method, pointer field
type w2[T any] struct{}

type s_two struct{}

func (s_two) sink(id string) { log.Printf("two %s", id) }

func (*w2[T]) Handle(w http.ResponseWriter, r *http.Request) { s_two{}.sink(r.URL.Path) }

type box2 struct{ in *w2[int] }

func Reg2() any { return box2{} }

// 3. embedded value instance (promoted)
type w3[T any] struct{}

type s_three struct{}

func (s_three) sink(id string) { log.Printf("three %s", id) }

func (w3[T]) Handle(w http.ResponseWriter, r *http.Request) { s_three{}.sink(r.URL.Path) }

type box3 struct{ w3[int] }

func Reg3() any { return box3{} }

// 4. embedded *instance
type w4[T any] struct{}

type s_four struct{}

func (s_four) sink(id string) { log.Printf("four %s", id) }

func (*w4[T]) Handle(w http.ResponseWriter, r *http.Request) { s_four{}.sink(r.URL.Path) }

type box4 struct{ *w4[int] }

func Reg4() any { return box4{} }

// 5. two type args
type w5[K comparable, V any] struct{}

type s_five struct{}

func (s_five) sink(id string) { log.Printf("five %s", id) }

func (w5[K, V]) Handle(w http.ResponseWriter, r *http.Request) { s_five{}.sink(r.URL.Path) }

type box5 struct{ in w5[string, int] }

func Reg5() any { return box5{} }

// 6. nested instance
type w6[T any] struct{}

type s_six struct{}

func (s_six) sink(id string) { log.Printf("six %s", id) }

func (w6[T]) Handle(w http.ResponseWriter, r *http.Request) { s_six{}.sink(r.URL.Path) }

type box6 struct{ in w6[w6[int]] }

func Reg6() any { return box6{} }

// 7. self-referential method signature
type w7[T any] struct{}

func (l w7[T]) Next() w7[T] { return l }
type s_seven struct{}

func (s_seven) sink(id string) { log.Printf("seven %s", id) }

func (w7[T]) Handle(w http.ResponseWriter, r *http.Request) { s_seven{}.sink(r.URL.Path) }

type box7 struct{ in w7[int] }

func Reg7() any { return box7{} }

// 8. non-generic baseline
type w8 struct{}

type s_eight struct{}

func (s_eight) sink(id string) { log.Printf("eight %s", id) }

func (w8) Handle(w http.ResponseWriter, r *http.Request) { s_eight{}.sink(r.URL.Path) }

type box8 struct{ in w8 }

func Reg8() any { return box8{} }

// 9. boxed directly (expanded): control
type w9[T any] struct{}

type s_nine struct{}

func (s_nine) sink(id string) { log.Printf("nine %s", id) }

func (w9[T]) Handle(w http.ResponseWriter, r *http.Request) { s_nine{}.sink(r.URL.Path) }

func Reg9() any { return w9[int]{} }

// 10. not boxed at all
type w10[T any] struct{}

type s_ten struct{}

func (s_ten) sink(id string) { log.Printf("ten %s", id) }

func (w10[T]) Handle(w http.ResponseWriter, r *http.Request) { s_ten{}.sink(r.URL.Path) }

type box10 struct{ in w10[int] }

func use10() { _ = box10{} }
