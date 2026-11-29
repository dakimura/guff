package main

import "example.com/fc/b"

// name = Conv (govet-findcall-conv): a bare type identifier is a type and is
// excluded; a qualified one is not in Types and is reported, like a
// qualified function.
type Conv int

func conv() {
	_ = Conv(1)
	_ = b.Conv(2)
	b.Conv2()
	_ = (Conv)(3)
	var c Conv
	_ = c.Conv()
}

func (Conv) Conv() int { return 0 }
