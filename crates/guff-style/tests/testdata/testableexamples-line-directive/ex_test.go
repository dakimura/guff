package p

import "fmt"

// Before the directive: reported where it is.
func ExampleF() {
	fmt.Println(F())
}

//line ex_test.go:200
func ExampleF_second() {
	fmt.Println(F())
}

func ExampleF_ok() {
	fmt.Println(F())
	// Output: 1
}

func ExampleF_third() { fmt.Println(F()) }

//line generated_test.go:300:5
func ExampleF_withcol() {
	fmt.Println(F())
}
