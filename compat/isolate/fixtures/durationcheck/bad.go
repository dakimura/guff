package p

import "time"

func Bad(d time.Duration) time.Duration {
	return d * time.Second // duration * duration
}

// durationcheck reports the multiplication it found, and the message quotes the
// expression — so each shape is a different sentence.
func Reversed(d time.Duration) time.Duration {
	return time.Second * d
}

func BothVars(a, b time.Duration) time.Duration {
	return a * b
}

// A parenthesised conversion is not the `time.Duration(x)` cast durationcheck
// accepts: upstream matches `e.Fun.(*ast.SelectorExpr)` without unparen, so
// `(time.Duration)(n)` is reported and `time.Duration(n)` is not.
func ParenCast(n int) time.Duration {
	return (time.Duration)(n) * time.Second
}

func ParenCastRight(n int) time.Duration {
	return time.Second * (time.Duration)(n)
}

func PlainCast(n int) time.Duration {
	return time.Duration(n) * time.Second
}

// Parentheses around the whole cast, or around its argument, keep it
// acceptable: the operand is unwrapped by the ParenExpr arm, not the callee.
func ParenAroundCast(n int) time.Duration {
	return (time.Duration(n)) * time.Second
}

func ParenArg(n int) time.Duration {
	return time.Duration((n)) * (time.Second)
}

func ParenCastOfDuration(d time.Duration) time.Duration {
	return (time.Duration)(d) * time.Second
}

func ParenCastAssign(n int) time.Duration {
	d := time.Second
	d *= (time.Duration)(n)
	return d
}
