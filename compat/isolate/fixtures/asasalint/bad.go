package p

func A(args ...interface{}) int {
	return len(args)
}

func B(args []interface{}) int {
	return A(args)
}

// asasalint quotes the call it objects to, so each site is its own sentence —
// and a `...` spread is the negative it accepts.
func C(args []interface{}) int {
	return A(args, args)
}

func Spread(args []interface{}) int {
	return A(args...)
}

// A built-in callee has the signature go/types records for the call
// (`recordBuiltinType`). `append(is, js)` is `func([]interface{},
// ...interface{}) []interface{}`, so its last argument is a []any passed as
// any. With `[]any` the element is the alias `any`, not an *types.Interface,
// and asasalint does not look through it — on either side.
func Appends(is, js []interface{}, xs, ys []any) {
	is = append(is, js)
	is = append(is, js...)
	is = append(is, js, js)
	xs = append(xs, ys)
	is = append(is, ys)
	xs = append(xs, js)
	_, _ = is, xs
}
