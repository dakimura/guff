package a

type B struct{}

func lastType(a, b int, string) {}

func lastName(a int, b) {}

func qualified(a int, b.C) {}

func variadic(a int, ...string) {}

func results() (a int, string) { return }

var function func(a int, string)

func (r B, x) receiver() {}

func types(a, b int, []string, c string) {}
