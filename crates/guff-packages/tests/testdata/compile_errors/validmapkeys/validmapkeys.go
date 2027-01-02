// Package validmapkeys has map types whose key can be compared.
package validmapkeys

import (
	"fmt"
	"reflect"
	"time"
)

type Key[T comparable] struct{ v T }
type Set[T comparable] map[T]struct{}
type Node struct {
	next *Node
	set  map[Key[*Node]]Node
	m    map[Key[int]]Set[Key[*Node]]
}
type Any map[any]map[error]int
type Num interface{ ~int | ~float64 }

func sum[K Num, C interface{ comparable; String() string }](m map[K]int, n map[C]int, o map[[2]K]struct{}) {
	fmt.Printf("%s", len(m)+len(n)+len(o))
}

var _ map[reflect.Type]map[time.Time]map[reflect.Value]map[chan []int]map[complex128]int
var _ map[struct{ a any; b [2]fmt.Stringer }]int

func local() {
	type k struct{ n *k }
	_ = map[k]int{}
}
