// Package redefined declares its own println in one file.
package redefined

func println(...any) {}

func quiet() {
	println("mine")
	print("builtin")
}
