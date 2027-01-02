// Package packagearity has package declarations with too many or too few values.
package packagearity

func two() (int, int) { return 1, 2 }

const A, B = 1
const C = 1, 2
const D, E, F = 1, 2
const G int = 1, "x" + "y"
const J, K = 1, 2, 3, 4

const (
	LA, LB = iota, iota + 1
	LC
	LD, LE, LF
	LG, LH
)

const (
	P = iota
	Q, R
)

var a, b = 1
var c = 1, 2
var d, e, f = 1, 2
var g, h = 1, 2, two()
var i, j int = 1
var k int = 1, 2
var l, m, n int = 1, 2
var o, p, q = two()
var r = two()
var s, t = two(), 1, 2
var x, y, z = undefined, 1
