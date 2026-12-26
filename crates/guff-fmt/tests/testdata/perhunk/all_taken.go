package perhunk

import "os"

// errcheck takes every changed line.
func allTaken() {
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
	os.Remove( "x" )
}
