package commentscan

import "fmt"

func lineDirective() {
	var a = 1
//line generated.txt:100
	var b = 2 // trailing
	var c = 3
	fmt.Println(a, b, c)
	if a > 0 {
		fmt.Println(a)
	}
	fmt.Println(b)
}
