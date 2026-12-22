package ifacesig

import (
	"io"
	u "unsafe"
)

// Each pair is one interface and one type that has a method of that name. The
// type satisfies the interface, or the method is unused.

type named struct{ X int }
type other struct{ X int }
type aliased = named

type wrap[T any] struct{ V T }

// The same name, another signature.
type cloner interface{ clone() cloner }

type goodClone struct{}
type badClone struct{}

func (goodClone) clone() cloner { return nil }
func (badClone) clone() any     { return nil }

type params interface{ take(int, string) }

type goodParams struct{}
type swappedParams struct{}
type fewerParams struct{}
type extraResult struct{}

func (goodParams) take(int, string)        {}
func (swappedParams) take(string, int)     {}
func (fewerParams) take(int)               {}
func (extraResult) take(int, string) error { return nil }

type variadic interface{ log(...int) }

type goodVariadic struct{}
type sliceVariadic struct{}

func (goodVariadic) log(...int) {}
func (sliceVariadic) log([]int) {}

// Every method is needed.
type pair interface {
	left()
	right()
}

type bothSides struct{}
type leftOnly struct{}
type leftAndWrongRight struct{}
type mixedReceivers struct{}

func (bothSides) left()                {}
func (bothSides) right()               {}
func (leftOnly) left()                 {}
func (leftAndWrongRight) left()        {}
func (leftAndWrongRight) right() error { return nil }
func (mixedReceivers) left()           {}
func (*mixedReceivers) right()         {}

// An exported method is used either way; its partner is not.
type half interface {
	Shown()
	hidden()
}

type wholeHalf struct{}
type wrongHalf struct{}

func (wholeHalf) Shown()     {}
func (wholeHalf) hidden()    {}
func (wrongHalf) Shown() int { return 0 }
func (wrongHalf) hidden()    {}

// The shapes of a type.
type shapes interface {
	basic(byte, rune, any)
	comp([3]int, []string, map[string]int, *named)
	chans(chan int, <-chan int, chan<- int)
	funcs(func(int) error, func(...string))
	anon(struct {
		A int `k:"v"`
	}, interface{ M() })
	alias(aliased, wrap[int], io.Reader, u.Pointer)
}

type goodShapes struct{}

func (goodShapes) basic(uint8, int32, interface{})                 {}
func (goodShapes) comp([3]int, []string, map[string]int, *aliased) {}
func (goodShapes) chans(chan int, <-chan int, chan<- int)          {}
func (goodShapes) funcs(func(n int) error, func(ss ...string))     {}
func (goodShapes) anon(struct {
	A int `k:"v"`
}, interface{ M() }) {
}
func (goodShapes) alias(named, wrap[int], io.Reader, u.Pointer) {}

// One difference per type.
type arr interface{ arrLen([3]int) }
type arrLen struct{}

func (arrLen) arrLen([4]int) {}

type dir interface{ chanDir(<-chan int) }
type chanDir struct{}

func (chanDir) chanDir(chan int) {}

type key interface{ mapKey(map[string]int) }
type mapKey struct{}

func (mapKey) mapKey(map[int]int) {}

type ptr interface{ pointer(*named) }
type pointer struct{}

func (pointer) pointer(named) {}

type nam interface{ namedType(named) }
type namedType struct{}

func (namedType) namedType(other) {}

type tag interface {
	structTag(struct {
		A int `k:"v"`
	})
}
type structTag struct{}

func (structTag) structTag(struct {
	A int `k:"w"`
}) {}

type field interface{ structField(struct{ A int }) }
type structField struct{}

func (structField) structField(struct{ B int }) {}

type arg interface{ typeArg(wrap[int]) }
type typeArg struct{}

func (typeArg) typeArg(wrap[string]) {}

type fnRes interface{ fnResult(func() int) }
type fnResult struct{}

func (fnResult) fnResult(func() string) {}

// Upstream compares two unnamed interfaces by their number of methods only.
type ifc interface{ ifaceCount(interface{ M() }) }
type sameCount struct{}
type otherCount struct{}

func (sameCount) ifaceCount(interface{ N(int) string }) {}
func (otherCount) ifaceCount(interface {
	M()
	N()
}) {
}

// A field of the right name and type is not a method.
type stopper interface{ stop() }
type stopField struct{ stop func() }
type stopEmbed struct{ stopField }

func Live() []any {
	return []any{
		goodClone{}, badClone{},
		goodParams{}, swappedParams{}, fewerParams{}, extraResult{},
		goodVariadic{}, sliceVariadic{},
		bothSides{}, leftOnly{}, leftAndWrongRight{}, mixedReceivers{},
		wholeHalf{}, wrongHalf{},
		goodShapes{}, arrLen{}, chanDir{}, mapKey{}, pointer{}, namedType{},
		structTag{}, structField{}, typeArg{}, fnResult{},
		sameCount{}, otherCount{}, stopEmbed{},
	}
}

// Satisfying an interface does not keep the type alive.
type deadPair struct{}

func (deadPair) left()  {}
func (deadPair) right() {}
