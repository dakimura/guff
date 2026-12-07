package spew

import (
	"io"
	"reflect"
	"regexp"
)

var (
	uint8Type       = reflect.TypeOf(uint8(0))
	cCharRE         = regexp.MustCompile(`^.*\._Ctype_char$`)
	cUnsignedCharRE = regexp.MustCompile(`^.*\._Ctype_unsignedchar$`)
	cUint8tCharRE   = regexp.MustCompile(`^.*\._Ctype_uint8_t$`)
)

type dumpState struct {
	w                io.Writer
	depth            int
	pointers         map[uintptr]int
	ignoreNextType   bool
	ignoreNextIndent bool
	cs               *ConfigState
}

func (d *dumpState) indent() {
	panic("stub")
}
func (d *dumpState) unpackValue(v reflect.Value) reflect.Value {
	panic("stub")
}
func (d *dumpState) dumpPtr(v reflect.Value) {
	panic("stub")
}
func (d *dumpState) dumpSlice(v reflect.Value) {
	panic("stub")
}
func (d *dumpState) dump(v reflect.Value) {
	panic("stub")
}
func fdump(cs *ConfigState, w io.Writer, a ...interface{}) {
	panic("stub")
}
func Fdump(w io.Writer, a ...interface{}) {
	panic("stub")
}
func Sdump(a ...interface{}) string {
	panic("stub")
}
func Dump(a ...interface{}) {
	panic("stub")
}
