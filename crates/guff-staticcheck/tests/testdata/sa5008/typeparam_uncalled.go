// Package uncalled has type parameters whose constraint is a single type and
// that nothing instantiates: go/types wraps such a constraint in an interface
// when it finishes the package.
package uncalled

type (
	Uint[P int] struct {
		F P `json:",string"`
	}
	Ustr[P string] struct {
		F P `json:",string"`
	}
	Uptr[P *int,] struct {
		F P `json:",string"`
	}
	Uchan[P chan int] struct {
		F P `json:",string"`
	}
	Ustruct[P struct{}] struct {
		F P `json:",string"`
	}
	Uslice[P []int] struct {
		F P `json:",string"`
	}
	Uif[P interface{ int }] struct {
		F P `json:",string"`
	}
	Uifc[P interface{ chan int }] struct {
		F P `json:",string"`
	}
	Uunion[P int | string] struct {
		F P `json:",string"`
	}
	Uunionc[P int | chan int] struct {
		F P `json:",string"`
	}
	Utilde[P ~int] struct {
		F P `json:",string"`
	}
	Uany[P any] struct {
		F P `json:",string"`
	}
	Upair[A, B int] struct {
		F A `json:",string"`
		G B `json:",string"`
	}
	Upairc[A, B chan int] struct {
		F A `json:",string"`
		G B `json:",string"`
	}
	Uderef[P int, Q *P] struct {
		F Q `json:",string"`
	}
	Unamed[P N] struct {
		F P `json:",string"`
	}
	Unamedc[P C] struct {
		F P `json:",string"`
	}
	Unest[P int] struct {
		F Pair[P] `json:",string"`
		G *P      `json:",string"`
	}
	N           int
	C           chan int
	A           = int
	Ualias[P A] struct {
		F P `json:",string"`
	}
	Pair[P int] struct{ X P }
)

type Recv[P int] struct{ X P }

func (r Recv[Q]) M() any {
	type L struct {
		F Q `json:",string"`
	}
	return L{}
}

type RecvC[P chan int] struct{ X P }

func (r RecvC[Q]) M() any {
	type L struct {
		F Q `json:",string"`
	}
	return L{}
}

func (r Recv[Q]) G[R int, S chan int](R, S) any {
	return struct {
		F R `json:",string"`
		G S `json:",string"`
	}{}
}

func Fn[P int](P) any {
	return struct {
		F P `json:",string"`
	}{}
}

func Fnc[P chan int](P) any {
	return struct {
		F P `json:",string"`
	}{}
}
