package p

const _ = 1i / (1e-200 + 1e-200i)
const _ = 1i / 0i
const _ = 1 / 0i
const _ = 1i / (1e-100 + 0i)
const _ = 1i / (0 + 1e-200i)
const _ = 1.0 / 1e-400
const _ = 1 / 1e-600000000i
const _ = 1i / 1e-600000000
const _ = 1i / 1e-600000000i
const _ = 1 / (1e-600000000 + 1e-600000000i)
const _ = 1i / (1e-600000000 + 1i)
const _ = 1i / (1e-400000000 + 1e-400000000i)
const _ = 1.5 / 1e-600000000
const _ = 1 / 1e-600000000
const _ = 1i % 1e-600000000i

func f() {
	var c complex128
	_ = c / (1e-600000000 + 1e-600000000i)
	const k complex64 = 1i
	_ = k / 1e-600000000i
	c /= 1e-600000000i
	var g float64
	_ = g / 1e-600000000
	_ = c
}
