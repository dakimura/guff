package perhunk

import "os"

// errcheck takes the first and the last changed line; gofmt keeps the second.
func earlierLinter() {
	println(10)
	println(11)
	println(12)
	println(13)
	println(14)
	println(15)
	println(16)
	println(17)
	os.Remove( "x" )
	println(20)
	println(21)
	println(22)
	println(23)
	println(24)
	println(25)
	println(26)
	println(27)
	_ =  os.Args
	println(30)
	println(31)
	println(32)
	println(33)
	println(34)
	println(35)
	println(36)
	println(37)
	os.Remove( "x" )
}
