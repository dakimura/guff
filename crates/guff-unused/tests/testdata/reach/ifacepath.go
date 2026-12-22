package ifacepath

import (
	"fmt"
	"testing"
)

type ab interface {
	a()
	b()
}

// Half of the interface is the embedded type's, half is the outer type's.
type hasA struct{}

func (hasA) a() {}

type joined struct{ hasA }

func (joined) b() {}

// The embedded type alone satisfies nothing.
type loneA struct{}

func (loneA) a() {}

type notJoined struct{ loneA }

func (notJoined) b() int { return 0 }

// Two levels, through a pointer.
type deepA struct{}

func (*deepA) a() {}

type midA struct{ *deepA }

type deepOuter struct{ midA }

func (deepOuter) b() {}

// Hidden by a method of the outer type.
type shadowed struct{}

func (shadowed) a() {}
func (shadowed) b() {}

type shadowing struct{ shadowed }

func (shadowing) a() {}

type hiddenAll struct{ shadowed2 }

type shadowed2 struct{}

func (shadowed2) a() {}
func (shadowed2) b() {}

func (hiddenAll) a() {}
func (hiddenAll) b() {}

// Ambiguous at the same depth: in no method set.
type amb1 struct{}
type amb2 struct{}

func (amb1) a() {}
func (amb1) b() {}
func (amb2) a() {}

type ambiguous struct {
	amb1
	amb2
}

func (ambiguous) b() {}

// The exported counterparts.
type expo struct{}

func (expo) Exported() {}

type useExpo struct{ expo }

type hideExpo struct{ expo2 }

type expo2 struct{}

func (expo2) Exported() {}

func (hideExpo) Exported() {}

type hideByField struct {
	expo3
	Exported int
}

type expo3 struct{}

func (expo3) Exported() {}

type amb3 struct{}
type amb4 struct{}

func (amb3) Twice() {}
func (amb4) Twice() {}

type ambExported struct {
	amb3
	amb4
}

// An embedded interface contributes its methods.
type embedsIface struct{ ab }

type embedsStringer struct{ fmt.Stringer }

type half interface{ a() }

type embedsHalf struct{ half }

func (embedsHalf) b() {}

type useless interface{ lonely() int }

type embedsUseless struct{ useless2 }

type useless2 interface{ lonely2(int) int }

// An interface made of embedded ones.
type parts interface {
	fmt.Stringer
	half
	c()
}

type allParts struct{}

func (allParts) String() string { return "" }
func (allParts) a()             {}
func (allParts) c()             {}

type someParts struct{}

func (someParts) a() {}
func (someParts) c() {}

type only interface{ inner }

type inner interface{ d() }

type hasD struct{}

func (hasD) d() {}

// A method of another package's interface is not this package's `private`.
type tb interface {
	testing.TB
	private()
}

type viaTB struct{ testing.TB }

func (viaTB) private() {}

type noTB struct{}

func (noTB) private() {}

// Type sets are not looked at.
type constraint interface {
	~int
	e()
}

type strE string

func (strE) e() {}

// A defined type has the fields, not the methods, of the type it is based on.
type fromStruct joinedBase

type joinedBase struct{ hasF }

type hasF struct{}

func (hasF) f() {}

type fer interface{ f() }

// Generic types, declared and embedded.
type genBase[T any] struct{ v T }

func (g genBase[T]) load() T { return g.v }

type loader interface{ load() int }

type intOuter struct{ genBase[int] }

type genStr[T any] struct{ v T }

func (g genStr[T]) loadStr() T { return g.v }

type strLoader interface{ loadStr() string }

type intOuter2 struct{ genStr[int] }

type genOuter[T any] struct{ genKeep[T] }

type genKeep[T any] struct{ v T }

func (g genKeep[T]) keep(T) {}

type keeper interface{ keep(string) }

func Live() []any {
	return []any{
		joined{}, notJoined{}, deepOuter{}, shadowing{}, hiddenAll{},
		ambiguous{}, useExpo{}, hideExpo{}, hideByField{}, ambExported{},
		embedsIface{}, embedsStringer{}, embedsHalf{}, embedsUseless{},
		allParts{}, someParts{}, hasD{}, viaTB{}, noTB{}, strE(""),
		fromStruct{}, intOuter{}, intOuter2{}, genOuter[int]{},
	}
}
