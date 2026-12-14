package a

import _ "unsafe"

//go:linkname nanotime runtime.nanotime
func nanotime() int64

//go:linkname v runtime.v
var v int

type G[P any] struct{}

func (G[P]) m()

func unlinked() int

func _()
