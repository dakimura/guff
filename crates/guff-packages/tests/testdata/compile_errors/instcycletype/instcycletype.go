package instcycletype

type U[P, Q any] struct{ u *U[Q, []P] }

func F(u U[int, string]) { _ = u.u.u }
