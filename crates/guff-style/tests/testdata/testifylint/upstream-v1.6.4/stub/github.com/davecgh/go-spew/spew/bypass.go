package spew

import (
	"reflect"
	"unsafe"
)

const (
	UnsafeDisabled = false
	ptrSize        = unsafe.Sizeof((*byte)(nil))
)

type flag uintptr

var (
	flagRO   flag
	flagAddr flag
)

const flagKindMask = flag(0x1f)

var okFlags = []struct{ ro, addr flag }{{ro: 1 << 5, addr: 1 << 7}, {ro: 1<<5 | 1<<6, addr: 1 << 8}}
var flagValOffset = func() uintptr {
	field, ok := reflect.TypeOf(reflect.Value{}).FieldByName("flag")
	if !ok {
		panic("reflect.Value has no flag field")
	}
	return field.Offset
}()

func flagField(v *reflect.Value) *flag {
	panic("stub")
}
func unsafeReflectValue(v reflect.Value) reflect.Value {
	panic("stub")
}
func init() {
	panic("stub")
}
