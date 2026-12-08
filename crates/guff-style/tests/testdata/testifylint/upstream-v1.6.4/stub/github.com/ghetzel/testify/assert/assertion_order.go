package assert

import (
	"reflect"
)

func compare(obj1, obj2 interface{}, kind reflect.Kind) (int, bool) {
	panic("stub")
}
func Greater(t TestingT, e1 interface{}, e2 interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func GreaterOrEqual(t TestingT, e1 interface{}, e2 interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func Less(t TestingT, e1 interface{}, e2 interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
func LessOrEqual(t TestingT, e1 interface{}, e2 interface{}, msgAndArgs ...interface{}) bool {
	panic("stub")
}
