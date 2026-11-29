package b

func println(s string) {}

func Println[T any](v T) {}

type Conv int

func Conv2() {}

func Use() { println("in b") }
