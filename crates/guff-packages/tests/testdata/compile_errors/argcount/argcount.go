// Package argcount does not compile: argument counts, `...` and sends, which
// the compiler reports at the last argument or the start of the call or
// statement, where go/types has the closing parenthesis, the `...` or the `<-`.
package argcount

func two(int, int) {}

func calls(n int, ns []int, recv <-chan int) {
	two()
	two(n + 1)
	two(ns...)
	_ = len()
	_ = len(ns, ns)
	println(ns...)
	_ = make([]int)
	_ = make([]int, 5, 2)
	recv <- 1
}
