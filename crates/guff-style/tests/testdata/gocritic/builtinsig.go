package gocritic

import "unsafe"

// A call to a built-in has the signature go/types records for that call
// (`recordBuiltinType`): `append(opts, f, f)` is `func([]bOpt, ...bOpt) []bOpt`,
// so dupOption sees a variadic of option funcs. `unsafe.Add` is not in
// go-critic's builtin list, so unlambda compares the literal against its
// recorded signature; `len` is in the list and stays silent.

type bOpt func(int)

func dupOptionAppend(opts []bOpt, f bOpt) []bOpt {
	return append(opts, f, f)
}

func dupOptionAppendNoDup(opts []bOpt, f, g bOpt) []bOpt {
	return append(opts, f, g)
}

func dupOptionAppendNotFunc(xs []int) []int {
	return append(xs, 1, 1)
}

func unlambdaUnsafe() {
	_ = func(p unsafe.Pointer, n int) unsafe.Pointer { return unsafe.Add(p, n) }
	_ = func(b *byte, n int) string { return unsafe.String(b, n) }
	_ = func(s string) *byte { return unsafe.StringData(s) }
	_ = func(p unsafe.Pointer, n int8) unsafe.Pointer { return unsafe.Add(p, n) }
	_ = func(s []int) int { return len(s) }
	_ = func(n int) []int { return make([]int, n) }
}
