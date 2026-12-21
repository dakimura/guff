// A whole-file example (an Example plus another top-level declaration)
// without output is reported at the package name, which sits after a
// directive that moves it far from its physical line.

//line whole_test.go:40
package p_test

import "fmt"

type T struct{}

func Example() {
	fmt.Println(T{})
}
