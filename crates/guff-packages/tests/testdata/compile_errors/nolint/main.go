package main //nolint:all // the compiler's report is placed on this line

func number() int {
	return "x" //nolint:typecheck
}

func main() { number() }
