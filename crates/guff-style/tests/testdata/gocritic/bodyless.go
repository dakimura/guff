package gocritic

import "os"

type blBig [100]int

// Implemented in assembly: `WalkHandler.EnterFunc` skips a function without a
// body, and only paramTypeCombine overrides it.

func blHuge(Upper blBig, len int, os int)

func blResults() (a int, b string, c error, d int, e int, f int)

func blUnnamed() (int, string, error, int, int, int)

func blPtr(m *map[string]int, c *chan int) *interface{}

func (len blBig) blRecv(cap blBig)

func blHugeBody(Upper blBig, len int, os int) { _ = os }

func blResultsBody() (a int, b string, c error, d int, e int, f int) { return }

func blUnnamedBody() (int, string, error, int, int, int) { return 0, "", nil, 0, 0, 0 }

func blPtrBody(m *map[string]int, c *chan int) *interface{} { return nil }

func (len blBig) blRecvBody(cap blBig) {}

func blPtrUnnamed(*interface {
	M() // comment
}, *interface{ M(int) }, *map[string][]int, *chan<- func(a, b int) error, *(map[int]int), *(interface{})) {
}

var _ = os.Args
