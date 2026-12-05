package p

// 3 + 5*2^-509: rounding to 508 bits toward zero gives 3.
const a int = (0x3p5000 + 0x5p4491) / 0x1p5000
const an int = -(0x3p5000 + 0x5p4491) / 0x1p5000

// 3 - 7*2^-509: rounding away from zero gives 3.
const b int = (0x3p5000 - 0x7p4491) / 0x1p5000
const bn int = -(0x3p5000 - 0x7p4491) / 0x1p5000

// 3 + 9*2^-509 and 3 + 2^-400: neither direction gives an integer.
const c int = (0x3p5000 + 0x9p4491) / 0x1p5000
const d int = (0x3p5000 + 0x1p4600) / 0x1p5000

// 2^511 - 1/2: truncating to 508 bits leaves 2^511 - 8.
const e = (0x1p5511 - 0x1p4999) / 0x1p5000 >> 0
const en = -(0x1p5511 - 0x1p4999) / 0x1p5000 >> 0

// 2^510 + 1/2 truncates to 2^510.
const g = (0x1p5510 + 0x1p4999) / 0x1p5000 >> 0

// Shift counts and array lengths go through ToInt too.
const h = 1 << ((0x3p5000 + 0x5p4491) / 0x1p5000)
const k = 1 << ((0x3p5000 + 0x9p4491) / 0x1p5000)

var arr [(0x3p5000 - 0x7p4491) / 0x1p5000]int
var arr2 [(0x3p5000 + 0x9p4491) / 0x1p5000]int

// A complex with a zero imaginary part.
const m int = (0x3p5000 + 0x5p4491) / 0x1p5000 + 0i
