// Package a declares enums whose constants name constants of packages the
// run does not analyse (std, and modules replaced in from ext/ and other/):
// with only-iota-constants / disregard-constants-bitwise their membership
// follows those constants' own value expressions.
package a

import (
	"io/fs"
	"time"

	"example.com/ext"
	"example.com/other"
)

type Y int

const (
	Y0 Y = Y(fs.ModeDir)
	Y1 Y = 1
	Y2 Y = 2
	Y3 Y = Y(time.Saturday) + 3
	Y4 Y = 77
)

func y(v Y) {
	switch v {
	case Y4:
	}
}

type X int

const (
	X0 X = ext.A
	X1 X = ext.Plain
	X2 X = ext.ViaDeep
	X3 X = ext.ViaDeepPlain
	X4 X = ext.ViaDeepShift
	X5 X = ext.Dot
	X6 X = ext.DotPlain
	X7 X = ext.Renamed
	X8 X = ext.Not
	X9 X = X(ext.Size)
	X10 X = other.OShift + 100
	X11 X = 200
	X12 X = ext.Tagged
	X13 X = X(ext.FieldKey) + 300
	X14 X = X(ext.FieldName) + 400
	X15 X = X(ext.ArrayKey) + 500
)

func x(v X) {
	switch v {
	case X11:
	}
}

func wd(d time.Weekday) {
	switch d {
	case time.Monday:
	}
}

func fm(m fs.FileMode) {
	switch m {
	case fs.ModeDir:
	}
}

func e(v ext.E) {
	switch v {
	case ext.E2:
	}
}

func s(v ext.Shifted) {
	switch v {
	case ext.S0:
	}
}

var _ = map[ext.E]int{
	ext.E2: 1,
}

var _ = map[fs.FileMode]int{
	fs.ModePerm: 1,
}
