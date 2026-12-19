package objectuses

import (
	"log"
	"os"
)

func recSame(x, n int) int {
	if n == 0 {
		return work()
	}
	return recSame(x, n-1)
}

func recSwap(x, n int) int {
	if n == 0 {
		return work()
	}
	return recSwap(n, x)
}

func recBoth(x, n int) int {
	if n == 0 {
		return work()
	}
	return recBoth(x, x)
}

func selfAdd(x int) int {
	x = x + 1
	return work()
}

func condAssign(x int, c bool) int {
	if c {
		x = work()
	}
	return x
}

func overwriteRead(x int) int {
	x = work()
	return x * 2
}

func afterFatal(x int) int {
	if work() > 1 {
		os.Exit(1)
		println(x)
	}
	log.Fatal("no")
	return x
}

type R struct{ n int }

func (r *R) recMethod(x, n int) int {
	if n == 0 {
		return work()
	}
	return r.recMethod(x, n-1)
}

func genericShadow[T any](x T, y int) int {
	f := func(y int) int { return y }
	return f(work())
}

func litParams() int {
	f := func(a, b int) int { { b := 2; return b + work() } }
	return f(1, 2) + f(3, 4)
}

func keepReal(x int) int {
	_ = x
	return work()
}

func keepAfterAssign(x int) int {
	x = 3
	_ = x
	return work()
}

func ptrParam(x *int) int {
	*x = 1
	return work()
}

func goUse(x int) int {
	go func() { println(x) }()
	return work()
}

func recDead(x, n int) int {
	if n == 0 {
		log.Fatal("no")
		println(x)
	}
	return recDead(x, n-1)
}

func reassignDead(x int) int {
	if work() > 1 {
		os.Exit(1)
		println(x)
	}
	x = 3
	return x + work()
}

func fatalThenUse(x int) int {
	if work() > 1 {
		log.Fatalf("bad %d", work())
		return x
	}
	return work()
}

func phiOnlyVar(x int, c bool) int {
	if c {
		x = work()
	}
	var _ = x
	return work()
}

func UseB() {
	_ = recDead(1, 2) + recDead(3, 4)
	_ = reassignDead(1) + reassignDead(2)
	_ = fatalThenUse(1) + fatalThenUse(2)
	_ = phiOnlyVar(1, true) + phiOnlyVar(2, false)
	_ = recSame(1, 2) + recSame(3, 4)
	_ = recSwap(1, 2) + recSwap(3, 4)
	_ = recBoth(1, 2) + recBoth(3, 4)
	_ = selfAdd(1) + selfAdd(2)
	_ = condAssign(1, true) + condAssign(2, false)
	_ = overwriteRead(1) + overwriteRead(2)
	_ = afterFatal(1) + afterFatal(2)
	r := &R{}
	_ = r.recMethod(1, 2) + r.recMethod(3, 4)
	_ = genericShadow(1, 2) + genericShadow("a", 3)
	_ = litParams()
	_ = keepReal(1) + keepReal(2)
	_ = keepAfterAssign(1) + keepAfterAssign(2)
	a, b := 1, 2
	_ = ptrParam(&a) + ptrParam(&b)
	_ = goUse(1) + goUse(2)
}
