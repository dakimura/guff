package p

import "fmt"

func ExampleF() {
	fmt.Println("a") // Output: a
}

func ExampleF_block() {
	fmt.Println("a")
	/* Output: a */
}

func ExampleF_blockLines() {
	fmt.Println("a")
	/*
		Output:
		a
	*/
}

func ExampleF_notLast() {
	// Output: a
	fmt.Println("a")
	// Done.
}

func ExampleF_oneGroup() {
	fmt.Println("a")
	// A note.
	// Output: a
}

func ExampleF_trailingThenLine() {
	fmt.Println("a") // A note.
	// Output: a
}

func ExampleF_nested() {
	func() {
		fmt.Println("a")
		// Output: a
	}()
}

func ExampleF_after() {
	fmt.Println("a")
} // Output: a

func ExampleF_empty() {
	// Output:
}

func ExampleF_directive() {
	fmt.Println("a")
	//Output: a
}

func ExampleF_none() {
	fmt.Println("// Output: a")
}

func ExampleF_oneLine() { fmt.Println("日本") /* Output: 日本 */ }

func ExampleF_unordered() {
	fmt.Println("a")
	// UNORDERED OUTPUT: a
}
