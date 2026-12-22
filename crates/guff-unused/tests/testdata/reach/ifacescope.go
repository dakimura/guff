package ifacescope

// Where the interface is written does not matter.
type asserted struct{}

func (asserted) set(int) {}

type wrongAsserted struct{}

func (wrongAsserted) set(string) {}

func Assert(v any) {
	if s, ok := v.(interface{ set(int) }); ok {
		s.set(1)
	}
}

type inDead struct{}

func (inDead) onlyDead() {}

func dead() {
	type local interface{ onlyDead() }
	var _ local
}

type inParam struct{}

func (inParam) param() {}

func Param(interface{ param() }) {}

type inConstraint struct{}

func (inConstraint) constrain() {}

func Constraint[T interface{ constrain() }](T) {}

type inField struct{}

func (inField) fld() {}

type Holder struct {
	F interface{ fld() }
}

type inUnusedType struct{}

func (inUnusedType) unusedIface() {}

type neverUsed interface{ unusedIface() }

type inAlias struct{}

func (inAlias) viaAlias() {}

type aliasIface = interface{ viaAlias() }

type inCase struct{}

func (inCase) inSwitch() {}

func Switch(v any) int {
	switch v.(type) {
	case interface{ inSwitch() }:
		return 1
	}
	return 0
}

// Local types: the embedded field is what the interface keeps.
type part struct{}

func (part) piece() {}

type piecer interface{ piece() }

type part2 struct{}

func (part2) piece2() {}

type piecer2 interface{ piece2() int }

func Local() []any {
	type whole struct{ part }
	type whole2 struct{ part2 }
	return []any{whole{}, whole2{}}
}

// Generic interfaces.
type pusher[T any] interface {
	push(T)
	pop() T
}

type sameT struct{}

func (sameT) push(int) {}
func (sameT) pop() int { return 0 }

type mixedT struct{}

func (mixedT) push(int)    {}
func (mixedT) pop() string { return "" }

type numeric[T ~int | ~string] interface{ num(T) }

type goodNum struct{}

func (goodNum) num(int) {}

type badNum struct{}

func (badNum) num(float64) {}

type nested[T any] interface {
	many(map[string][]T, func(T) error)
}

type goodNested struct{}

func (goodNested) many(map[string][]int, func(int) error) {}

type badNested struct{}

func (badNested) many(map[string][]int, func(string) error) {}

type genericAlias[T any] = pusher2[T]

type pusher2[T any] interface{ push2(T) }

type viaGenericAlias struct{}

func (viaGenericAlias) push2(int) {}

func Live() []any {
	return []any{
		asserted{}, wrongAsserted{}, inDead{}, inParam{}, inConstraint{},
		inField{}, inUnusedType{}, inAlias{}, inCase{}, sameT{}, mixedT{},
		goodNum{}, badNum{}, goodNested{}, badNested{}, viaGenericAlias{},
	}
}
