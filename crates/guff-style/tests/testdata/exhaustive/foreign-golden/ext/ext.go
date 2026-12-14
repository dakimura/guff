package ext

import (
	"unsafe"

	. "example.com/ext/inner"
	"example.com/ext/deep"
	o "example.com/other"
)

const (
	B = iota
	BB
)

const A = B

const Plain = 5

const ViaDeep = deep.DeepChain

const ViaDeepPlain = deep.DeepPlain

const ViaDeepShift = deep.DeepShift

const Dot = InnerIota

const DotPlain = InnerPlain

const Renamed = o.O0

const Not = ^0

type st struct{ f int64 }

var v st

const f = iota

const Size = unsafe.Sizeof(v.f)

type E int

const (
	E0 E = iota
	E1
	E2 E = 10
	E3 E = 1 << 4
)

type Shifted int

const (
	S0 Shifted = 1 << iota
	S1
)

// Declared with iota only in a file the build excludes.
const Tagged = 3

// Names that only declare something (a field, a struct literal's key) are
// not constants, even where a constant of the same name exists.
const KeyConst = 1 << iota

type T struct{ KeyConst int }

const FieldKey = unsafe.Sizeof(T{KeyConst: 1})

const FieldName = unsafe.Sizeof(struct{ iota int }{})

// In an array literal the key is the constant.
const ArrayKey = len([...]int{KeyConst: 1})
