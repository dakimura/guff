package wsl

// Not gofmt'ed on purpose. Upstream takes the comment for one on the line of
// the brace, so its edit starts behind the statement and ends in front of it.
// golangci-lint --fix rejects that edit and writes nothing at all, so this file
// is in no golden case.

func AfterTheFirst() { println(1) // after

	println(2)
}
