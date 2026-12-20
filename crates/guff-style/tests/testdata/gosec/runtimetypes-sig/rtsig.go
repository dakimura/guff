// Package rtsig: gosec's taint call graph is ssautil.AllFunctions, rooted at
// Program.RuntimeTypes — the closure typesinternal.ForEachElement builds from
// every boxed type, which recurses into the parameters and results of each
// method in each visited type's method set. A method of an unexported type
// reached only that way is still a node, so its call to a log sink is an edge
// and G706 reports. Shapes marked "silent" are not reached, upstream or here.
package rtsig

import (
	"log"
	"net/http"
)

// 1. boxed T's method returns *inner1
type inner1 struct{}

func (p *inner1) sink(id string) { log.Printf("one %s", id) }
func (p *inner1) handler(w http.ResponseWriter, r *http.Request) { p.sink(r.URL.Path) }

type box1 struct{}

func (box1) Get() *inner1 { return nil }

func Reg1() any { return box1{} }

// 2. param side
type inner2 struct{}

func (p *inner2) sink(id string) { log.Printf("two %s", id) }
func (p *inner2) handler(w http.ResponseWriter, r *http.Request) { p.sink(r.URL.Path) }

type box2 struct{}

func (box2) Put(*inner2) {}

func Reg2() any { return box2{} }

// 3. nested signature
type inner3 struct{}

func (p *inner3) sink(id string) { log.Printf("three %s", id) }
func (p *inner3) handler(w http.ResponseWriter, r *http.Request) { p.sink(r.URL.Path) }

type box3 struct{}

func (box3) F() func(*inner3) { return nil }

func Reg3() any { return box3{} }

// 4. only *T boxed, value-receiver method
type inner4 struct{}

func (p *inner4) sink(id string) { log.Printf("four %s", id) }
func (p *inner4) handler(w http.ResponseWriter, r *http.Request) { p.sink(r.URL.Path) }

type box4 struct{}

func (box4) G() *inner4 { return nil }

func Reg4() any { return &box4{} }

// 5. generic type instance whose method returns *T
type inner5 struct{}

func (p *inner5) sink(id string) { log.Printf("five %s", id) }
func (p *inner5) handler(w http.ResponseWriter, r *http.Request) { p.sink(r.URL.Path) }

type box5[T any] struct{}

func (box5[T]) H() *T { return nil }

func Reg5() any { return box5[inner5]{} }

// 6. silent: not boxed
type inner6 struct{}

func (p *inner6) sink(id string) { log.Printf("six %s", id) }
func (p *inner6) handler(w http.ResponseWriter, r *http.Request) { p.sink(r.URL.Path) }

type box6 struct{}

func (box6) G() *inner6 { return nil }

func use6() { _ = box6{} }

// 7. transitive
type inner7b struct{}

func (p *inner7b) sink(id string) { log.Printf("sevenb %s", id) }
func (p *inner7b) handler(w http.ResponseWriter, r *http.Request) { p.sink(r.URL.Path) }

type inner7 struct{}

func (inner7) Next() *inner7b { return nil }

type box7 struct{}

func (box7) G() inner7 { return inner7{} }

func Reg6() any { return box7{} }

// 8. promoted method via embedding
type inner8 struct{}

func (p *inner8) sink(id string) { log.Printf("eight %s", id) }
func (p *inner8) handler(w http.ResponseWriter, r *http.Request) { p.sink(r.URL.Path) }

type emb8 struct{}

func (emb8) G() *inner8 { return nil }

type box8 struct{ emb8 }

func Reg7() any { return box8{} }

// 9. interface method signature
type inner9 struct{}

func (p *inner9) sink(id string) { log.Printf("nine %s", id) }
func (p *inner9) handler(w http.ResponseWriter, r *http.Request) { p.sink(r.URL.Path) }

type iface9 interface{ M() *inner9 }

type box9 struct{ f iface9 }

func Reg8() any { return box9{} }

// 10. pointer-receiver method of boxed value T (not in T's method set; *T is reached though)
type inner10 struct{}

func (p *inner10) sink(id string) { log.Printf("ten %s", id) }
func (p *inner10) handler(w http.ResponseWriter, r *http.Request) { p.sink(r.URL.Path) }

type box10 struct{}

func (*box10) G() *inner10 { return nil }

func Reg9() any { return box10{} }
// 11. silent: generic box with no method mentioning T
type inner11 struct{}

func (p *inner11) sink(id string) { log.Printf("eleven %s", id) }
func (p *inner11) handler(w http.ResponseWriter, r *http.Request) { p.sink(r.URL.Path) }

type box11[T any] struct{}

func (box11[T]) H() int { return 0 }

func Reg11() any { return box11[inner11]{} }

// 12. generic instance embedded in a boxed struct; promoted method returns *T
type inner12 struct{}

func (p *inner12) sink(id string) { log.Printf("twelve %s", id) }
func (p *inner12) handler(w http.ResponseWriter, r *http.Request) { p.sink(r.URL.Path) }

type gen12[T any] struct{}

func (gen12[T]) H() *T { return nil }

type box12 struct{ gen12[inner12] }

func Reg12() any { return box12{} }

// 13. *Instance boxed; pointer method takes func(T)
type inner13 struct{}

func (p *inner13) sink(id string) { log.Printf("thirteen %s", id) }
func (p *inner13) handler(w http.ResponseWriter, r *http.Request) { p.sink(r.URL.Path) }

type box13[T any] struct{ n int }

func (*box13[T]) Each(func(T)) {}

func Reg13() any { return &box13[inner13]{} }

// 14. an unexported method is walked too
type inner14 struct{}

func (p *inner14) sink(id string) { log.Printf("fourteen %s", id) }
func (p *inner14) handler(w http.ResponseWriter, r *http.Request) { p.sink(r.URL.Path) }

type box14 struct{}

func (box14) get() *inner14 { return nil }

func Reg14() any { return box14{} }

// 15. map / chan / slice elements of a result
type inner15 struct{}

func (p *inner15) sink(id string) { log.Printf("fifteen %s", id) }
func (p *inner15) handler(w http.ResponseWriter, r *http.Request) { p.sink(r.URL.Path) }

type box15 struct{}

func (box15) M() map[string]chan []*inner15 { return nil }

func Reg15() any { return box15{} }

// 16. silent: a blank package-level var is not a boxing site upstream
type inner16 struct{}

func (p *inner16) sink(id string) { log.Printf("sixteen %s", id) }
func (p *inner16) handler(w http.ResponseWriter, r *http.Request) { p.sink(r.URL.Path) }

type box16 struct{}

func (box16) G() *inner16 { return nil }

var _ any = box16{}

// 17. silent: a field type of a struct that is never boxed
type inner17 struct{}

func (p *inner17) sink(id string) { log.Printf("seventeen %s", id) }
func (p *inner17) handler(w http.ResponseWriter, r *http.Request) { p.sink(r.URL.Path) }

type box17 struct{ f *inner17 }

func use17() *box17 { return &box17{} }

// 18. an instance that appears only as a field type: nothing expands its
// methods, yet its method set is the origin's with *T substituted
type inner18 struct{}

func (p *inner18) sink(id string) { log.Printf("eighteen %s", id) }
func (p *inner18) handler(w http.ResponseWriter, r *http.Request) { p.sink(r.URL.Path) }

type inst18[T any] struct{}

func (inst18[T]) Get() *T { return nil }

type box18 struct{ in inst18[inner18] }

func Reg18() any { return box18{} }

// 19. the same through a pointer field and a pointer-receiver method
type inner19 struct{}

func (p *inner19) sink(id string) { log.Printf("nineteen %s", id) }
func (p *inner19) handler(w http.ResponseWriter, r *http.Request) { p.sink(r.URL.Path) }

type inst19[T any] struct{}

func (*inst19[T]) Get() *T { return nil }

type box19 struct{ in *inst19[inner19] }

func Reg19() any { return box19{} }

// 20. a generic interface instance as a field type: its method's *T
type inner20 struct{}

func (p *inner20) sink(id string) { log.Printf("twenty %s", id) }
func (p *inner20) handler(w http.ResponseWriter, r *http.Request) { p.sink(r.URL.Path) }

type getter20[T any] interface{ Get() *T }

type box20 struct{ g getter20[inner20] }

func Reg20() any { return box20{} }

// 21. the same embedded, so its method is promoted into box21's set
type inner21 struct{}

func (p *inner21) sink(id string) { log.Printf("twentyone %s", id) }
func (p *inner21) handler(w http.ResponseWriter, r *http.Request) { p.sink(r.URL.Path) }

type getter21[T any] interface{ Get() *T }

type box21 struct{ getter21[inner21] }

func Reg21() any { return box21{} }

// 22. a promoted method through an embedded *G[A]
type inner22 struct{}

func (p *inner22) sink(id string) { log.Printf("twentytwo %s", id) }
func (p *inner22) handler(w http.ResponseWriter, r *http.Request) { p.sink(r.URL.Path) }

type gen22[T any] struct{}

func (gen22[T]) Get() *T { return nil }

type box22 struct{ *gen22[inner22] }

func Reg22() any { return box22{} }

// 23. a generic method whose signature mentions its own type: the walk must
// still close (each substitution builds a fresh list23[inner23]) and reach
// inner23 through Prev's *T
type inner23 struct{}

func (p *inner23) sink(id string) { log.Printf("twentythree %s", id) }
func (p *inner23) handler(w http.ResponseWriter, r *http.Request) { p.sink(r.URL.Path) }

type list23[T any] struct{}

func (l list23[T]) Next() list23[T] { return l }
func (l list23[T]) Prev() (list23[T], *T) { return l, nil }

type box23 struct{ l list23[inner23] }

func Reg23() any { return box23{} }
