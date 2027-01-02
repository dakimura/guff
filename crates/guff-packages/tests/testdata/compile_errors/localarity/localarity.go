// Package localarity has local declarations with too many or too few values.
package localarity

func two() (int, int) { return 1, 2 }

func consts() {
	const A, B = 1
	const C = 1, 2
	const D, E, F = 1, 2
	const G int = 1, "x"
	const H int
	const I
	const J, K = 1, 2, 3, 4
	_, _, _, _, _, _, _, _, _, _, _ = A, B, C, D, E, F, G, H, I, J, K
}

func inherit() {
	const (
		A, B = iota, iota + 1
		C
		D, E, F
		G, H
	)
	const (
		P = iota
		Q, R
	)
	const (
		X
		Y = 1
	)
}

func vars() {
	var a, b = 1
	var c = 1, 2
	var d, e, f = 1, 2
	var g, h = 1, 2, 3
	var i, j int = 1
	var k int = 1, 2
	var l, m, n int = 1, 2
	var o, p, q = two()
	var r = two()
	var s, t = two(), 1, 2
	var x, y, z = undefined, 1
	_, _, _, _, _ = a, b, c, d, i
	p++
}
