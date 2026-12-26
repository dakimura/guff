package perhunk

import "os"

// The directive suppresses the first change only.
func nolintFirst() {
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
	_ =  os.Args
}
