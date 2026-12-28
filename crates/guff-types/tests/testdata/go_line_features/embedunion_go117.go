package p
type I interface{ ~int | ~string }
type J interface{ int }
type K interface{ ~int }
type L interface{ error; M() }
type N interface{ I }
