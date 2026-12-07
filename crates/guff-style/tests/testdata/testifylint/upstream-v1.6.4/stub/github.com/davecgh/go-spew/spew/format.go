package spew

import (
	"fmt"
	"reflect"
)

const supportedFlags = "0-+# "

type formatState struct {
	value          interface{}
	fs             fmt.State
	depth          int
	pointers       map[uintptr]int
	ignoreNextType bool
	cs             *ConfigState
}

func (f *formatState) buildDefaultFormat() (format string) {
	panic("stub")
}
func (f *formatState) constructOrigFormat(verb rune) (format string) {
	panic("stub")
}
func (f *formatState) unpackValue(v reflect.Value) reflect.Value {
	panic("stub")
}
func (f *formatState) formatPtr(v reflect.Value) {
	panic("stub")
}
func (f *formatState) format(v reflect.Value) {
	panic("stub")
}
func (f *formatState) Format(fs fmt.State, verb rune) {
	panic("stub")
}
func newFormatter(cs *ConfigState, v interface{}) fmt.Formatter {
	panic("stub")
}
func NewFormatter(v interface{}) fmt.Formatter {
	panic("stub")
}
