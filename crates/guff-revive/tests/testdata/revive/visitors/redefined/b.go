package redefined

func loud() {
	println("also mine")
	print("builtin")
}

type t struct{}

func (t) print(...any) {}
