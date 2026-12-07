package shapes

import "fmt"

// //line directives: upstream compares adjusted lines and reports at the
// adjusted position.

func lineDirTrailing() {
	fmt.Println("a")
//line linedir.go:400
}

func lineDirLeading() {
//line linedir.go:500

	fmt.Println("a")
}

func lineDirBackwards() {
	fmt.Println("a")

//line linedir.go:1
	fmt.Println("b")
}

func lineDirInline() { /*line linedir.go:700*/
	fmt.Println("a")
}

func lineDirJump() {
	fmt.Println("a")
	/*line linedir.go:800*/ fmt.Println("b")
}
