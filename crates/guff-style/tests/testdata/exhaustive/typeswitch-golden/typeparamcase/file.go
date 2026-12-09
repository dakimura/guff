package typeparamcase

type t1 struct{}
type t2 int
type t3 = t1

type I interface{ m() }
type A struct{}

func (A) m() {}

type B struct{}

func (B) m() {}

func (t1) m() {}
func (t2) m() {}

func f1(i I) {
	switch i.(type) {
	case A:
	}
}

func f2[R t1](i I) {
	switch i.(type) {
	case R:
	}
}

func f3[R *t1](i I) {
	switch i.(type) {
	case R:
	}
}

func f4[R t2](i I) {
	switch i.(type) {
	case R, A:
	}
}

func f5[R t3](i I) {
	switch i.(type) {
	case R:
	}
	_ = i.(R)
}

func f6[R t1 | float64](i I) {
	switch i.(type) {
	case R:
	}
}

func f7[R any](i I) {
	switch i.(type) {
	case R:
	}
}

func f8[R []int](i any) {
	_, _ = i.(R)
}

type G[R t2] struct{}

func (G[R]) g(i I) {
	switch i.(type) {
	case R:
	}
}
