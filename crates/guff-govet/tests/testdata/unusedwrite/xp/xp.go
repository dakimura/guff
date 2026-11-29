package xp

import "example.com/uw/dep"

func global()             { var a [8]int; a[dep.V] = 1 }
func call()               { var a [8]int; a[dep.F()] = 1 }
func inst()               { var a [8]int; a[dep.Gen[int]()] = 1 }
func method(t dep.T)      { var a [8]int; a[t.M()] = 1 }
func typedConst()         { var a [8]int; a[dep.Idx(2)] = 1 }
func param(i dep.Idx)     { var a [8]int; a[i] = 1 }
func conv(i dep.Idx)      { var a [8]int; a[int(i)] = 1 }
func methodExpr(t dep.T)  { var a [8]int; a[dep.T.M(t)] = 1 }
func field(s struct{ i dep.Idx }) { var a [8]int; a[s.i] = 1 }
