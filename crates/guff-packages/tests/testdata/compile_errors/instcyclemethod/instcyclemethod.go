package instcyclemethod

type G[T any] int

func (g G[T]) A[P any]() { g.B[*P]() }

func (g G[T]) B[Q any]() { g.A[*Q]() }
