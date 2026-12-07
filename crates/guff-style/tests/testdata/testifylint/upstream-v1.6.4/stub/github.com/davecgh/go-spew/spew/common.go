package spew

import (
	"io"
	"reflect"
	"sort"
)

var (
	panicBytes            = []byte("(PANIC=")
	plusBytes             = []byte("+")
	iBytes                = []byte("i")
	trueBytes             = []byte("true")
	falseBytes            = []byte("false")
	interfaceBytes        = []byte("(interface {})")
	commaNewlineBytes     = []byte(",\n")
	newlineBytes          = []byte("\n")
	openBraceBytes        = []byte("{")
	openBraceNewlineBytes = []byte("{\n")
	closeBraceBytes       = []byte("}")
	asteriskBytes         = []byte("*")
	colonBytes            = []byte(":")
	colonSpaceBytes       = []byte(": ")
	openParenBytes        = []byte("(")
	closeParenBytes       = []byte(")")
	spaceBytes            = []byte(" ")
	pointerChainBytes     = []byte("->")
	nilAngleBytes         = []byte("<nil>")
	maxNewlineBytes       = []byte("<max depth reached>\n")
	maxShortBytes         = []byte("<max>")
	circularBytes         = []byte("<already shown>")
	circularShortBytes    = []byte("<shown>")
	invalidAngleBytes     = []byte("<invalid>")
	openBracketBytes      = []byte("[")
	closeBracketBytes     = []byte("]")
	percentBytes          = []byte("%")
	precisionBytes        = []byte(".")
	openAngleBytes        = []byte("<")
	closeAngleBytes       = []byte(">")
	openMapBytes          = []byte("map[")
	closeMapBytes         = []byte("]")
	lenEqualsBytes        = []byte("len=")
	capEqualsBytes        = []byte("cap=")
)
var hexDigits = "0123456789abcdef"

func catchPanic(w io.Writer, v reflect.Value) {
	panic("stub")
}
func handleMethods(cs *ConfigState, w io.Writer, v reflect.Value) (handled bool) {
	panic("stub")
}
func printBool(w io.Writer, val bool) {
	panic("stub")
}
func printInt(w io.Writer, val int64, base int) {
	panic("stub")
}
func printUint(w io.Writer, val uint64, base int) {
	panic("stub")
}
func printFloat(w io.Writer, val float64, precision int) {
	panic("stub")
}
func printComplex(w io.Writer, c complex128, floatPrecision int) {
	panic("stub")
}
func printHexPtr(w io.Writer, p uintptr) {
	panic("stub")
}

type valuesSorter struct {
	values  []reflect.Value
	strings []string
	cs      *ConfigState
}

func newValuesSorter(values []reflect.Value, cs *ConfigState) sort.Interface {
	panic("stub")
}
func canSortSimply(kind reflect.Kind) bool {
	panic("stub")
}
func (s *valuesSorter) Len() int {
	panic("stub")
}
func (s *valuesSorter) Swap(i, j int) {
	panic("stub")
}
func valueSortLess(a, b reflect.Value) bool {
	panic("stub")
}
func (s *valuesSorter) Less(i, j int) bool {
	panic("stub")
}
func sortValues(values []reflect.Value, cs *ConfigState) {
	panic("stub")
}
