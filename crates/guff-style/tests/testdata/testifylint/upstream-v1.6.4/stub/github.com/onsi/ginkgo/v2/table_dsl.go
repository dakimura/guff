package ginkgo

import (
	"context"
	"reflect"
	"github.com/onsi/ginkgo/v2/types"
)

type EntryDescription string

func (ed EntryDescription) render(args ...interface{}) string {
	panic("stub")
}
func DescribeTable(description string, args ...interface{}) bool {
	panic("stub")
}
func FDescribeTable(description string, args ...interface{}) bool {
	panic("stub")
}
func PDescribeTable(description string, args ...interface{}) bool {
	panic("stub")
}

var XDescribeTable = PDescribeTable

func DescribeTableSubtree(description string, args ...interface{}) bool {
	panic("stub")
}
func FDescribeTableSubtree(description string, args ...interface{}) bool {
	panic("stub")
}
func PDescribeTableSubtree(description string, args ...interface{}) bool {
	panic("stub")
}

var XDescribeTableSubtree = PDescribeTableSubtree

type TableEntry struct {
	description  interface{}
	decorations  []interface{}
	parameters   []interface{}
	codeLocation types.CodeLocation
}

func Entry(description interface{}, args ...interface{}) TableEntry {
	panic("stub")
}
func FEntry(description interface{}, args ...interface{}) TableEntry {
	panic("stub")
}
func PEntry(description interface{}, args ...interface{}) TableEntry {
	panic("stub")
}

var XEntry = PEntry
var contextType = reflect.TypeOf(new(context.Context)).Elem()
var specContextType = reflect.TypeOf(new(SpecContext)).Elem()

func generateTable(description string, isSubtree bool, args ...interface{}) {
	panic("stub")
}
func invokeFunction(function interface{}, parameters []interface{}) []reflect.Value {
	panic("stub")
}
func validateParameters(function interface{}, parameters []interface{}, kind string, cl types.CodeLocation, hasContext bool) error {
	panic("stub")
}
func computeValue(parameter interface{}, t reflect.Type) reflect.Value {
	panic("stub")
}
