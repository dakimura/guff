package p
type A[T interface{}] = []T
var x A[int]
