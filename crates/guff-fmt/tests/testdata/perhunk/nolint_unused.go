package perhunk

import "os"

// The second directive is unused; the third suppresses the third change.
func nolintUnused() {
	println(10)
	println(11)
	println(12)
	println(13)
	println(14)
	println(15)
	println(16)
	println(17)
	_ =  os.Args //nolint:gofmt
	println(20)
	println(21)
	println(22)
	println(23)
	println(24)
	println(25)
	println(26)
	println(27)
	_ = os.Args //nolint:gofmt
	println(30)
	println(31)
	println(32)
	println(33)
	println(34)
	println(35)
	println(36)
	println(37)
	_ =  os.Args //nolint:gofmt
	println(40)
	println(41)
	println(42)
	println(43)
	println(44)
	println(45)
	println(46)
	println(47)
	_ = os.Args //nolint:gofumpt
}
