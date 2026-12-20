package groups

import "fmt"

func ExampleA() {
	fmt.Println("hi hi")
	// Output:
	// hi hi
}

func ExampleB() {
	fmt.Println("x")
	// note note before output
	// Output:
	// x x
}

func ExampleC() {
	fmt.Println("y") // Output: y y
	// y y
}
