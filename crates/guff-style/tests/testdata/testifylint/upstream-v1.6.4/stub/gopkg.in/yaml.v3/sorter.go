package yaml

import (
	"reflect"
)

type keyList []reflect.Value

func (l keyList) Len() int {
	panic("stub")
}
func (l keyList) Swap(i, j int) {
	panic("stub")
}
func (l keyList) Less(i, j int) bool {
	panic("stub")
}
func keyFloat(v reflect.Value) (f float64, ok bool) {
	panic("stub")
}
func numLess(a, b reflect.Value) bool {
	panic("stub")
}
