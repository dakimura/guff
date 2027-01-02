package unusedorder

// Only written, so `mu` of T4 is not met before its declaration.
func Set(p *T4) { p.mu = 1 }

type T1 struct{ mu int }
type T2 struct{ mu int }
type T3 struct{ mu int }
type T4 struct{ mu int }

// The key of a literal is a write as well.
func Make() K4 { return K4{key: 1} }

type K1 struct{ key int }
type K2 struct{ key int }
type K3 struct{ key int }
type K4 struct{ key int }

// Reading it is not.
func dead(p *R4) int { return p.read }

type R1 struct{ read int }
type R2 struct{ read int }
type R3 struct{ read int }
type R4 struct{ read int }

// What the write goes through is read.
func deadPath(p *P4) { p.path.n = 1 }

type P1 struct{ path N }
type P2 struct{ path N }
type P3 struct{ path N }
type P4 struct{ path N }

type N struct{ n int }
