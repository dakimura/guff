package yaml

import (
	"io"
	"reflect"
	"regexp"
)

type encoder struct {
	emitter  yaml_emitter_t
	event    yaml_event_t
	out      []byte
	flow     bool
	indent   int
	doneInit bool
}

func newEncoder() *encoder {
	panic("stub")
}
func newEncoderWithWriter(w io.Writer) *encoder {
	panic("stub")
}
func (e *encoder) init() {
	panic("stub")
}
func (e *encoder) finish() {
	panic("stub")
}
func (e *encoder) destroy() {
	panic("stub")
}
func (e *encoder) emit() {
	panic("stub")
}
func (e *encoder) must(ok bool) {
	panic("stub")
}
func (e *encoder) marshalDoc(tag string, in reflect.Value) {
	panic("stub")
}
func (e *encoder) marshal(tag string, in reflect.Value) {
	panic("stub")
}
func (e *encoder) mapv(tag string, in reflect.Value) {
	panic("stub")
}
func (e *encoder) fieldByIndex(v reflect.Value, index []int) (field reflect.Value) {
	panic("stub")
}
func (e *encoder) structv(tag string, in reflect.Value) {
	panic("stub")
}
func (e *encoder) mappingv(tag string, f func()) {
	panic("stub")
}
func (e *encoder) slicev(tag string, in reflect.Value) {
	panic("stub")
}
func isBase60Float(s string) (result bool) {
	panic("stub")
}

var base60float = regexp.MustCompile(`^[-+]?[0-9][0-9_]*(?::[0-5]?[0-9])+(?:\.[0-9_]*)?$`)

func isOldBool(s string) (result bool) {
	panic("stub")
}
func (e *encoder) stringv(tag string, in reflect.Value) {
	panic("stub")
}
func (e *encoder) boolv(tag string, in reflect.Value) {
	panic("stub")
}
func (e *encoder) intv(tag string, in reflect.Value) {
	panic("stub")
}
func (e *encoder) uintv(tag string, in reflect.Value) {
	panic("stub")
}
func (e *encoder) timev(tag string, in reflect.Value) {
	panic("stub")
}
func (e *encoder) floatv(tag string, in reflect.Value) {
	panic("stub")
}
func (e *encoder) nilv() {
	panic("stub")
}
func (e *encoder) emitScalar(value, anchor, tag string, style yaml_scalar_style_t, head, line, foot, tail []byte) {
	panic("stub")
}
func (e *encoder) nodev(in reflect.Value) {
	panic("stub")
}
func (e *encoder) node(node *Node, tail string) {
	panic("stub")
}
