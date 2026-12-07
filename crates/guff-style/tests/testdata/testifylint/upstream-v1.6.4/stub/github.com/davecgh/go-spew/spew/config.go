package spew

import (
	"fmt"
	"io"
)

type ConfigState struct {
	Indent                  string
	MaxDepth                int
	DisableMethods          bool
	DisablePointerMethods   bool
	DisablePointerAddresses bool
	DisableCapacities       bool
	ContinueOnMethod        bool
	SortKeys                bool
	SpewKeys                bool
}

var Config = ConfigState{Indent: " "}

func (c *ConfigState) Errorf(format string, a ...interface{}) (err error) {
	panic("stub")
}
func (c *ConfigState) Fprint(w io.Writer, a ...interface{}) (n int, err error) {
	panic("stub")
}
func (c *ConfigState) Fprintf(w io.Writer, format string, a ...interface{}) (n int, err error) {
	panic("stub")
}
func (c *ConfigState) Fprintln(w io.Writer, a ...interface{}) (n int, err error) {
	panic("stub")
}
func (c *ConfigState) Print(a ...interface{}) (n int, err error) {
	panic("stub")
}
func (c *ConfigState) Printf(format string, a ...interface{}) (n int, err error) {
	panic("stub")
}
func (c *ConfigState) Println(a ...interface{}) (n int, err error) {
	panic("stub")
}
func (c *ConfigState) Sprint(a ...interface{}) string {
	panic("stub")
}
func (c *ConfigState) Sprintf(format string, a ...interface{}) string {
	panic("stub")
}
func (c *ConfigState) Sprintln(a ...interface{}) string {
	panic("stub")
}
func (c *ConfigState) NewFormatter(v interface{}) fmt.Formatter {
	panic("stub")
}
func (c *ConfigState) Fdump(w io.Writer, a ...interface{}) {
	panic("stub")
}
func (c *ConfigState) Dump(a ...interface{}) {
	panic("stub")
}
func (c *ConfigState) Sdump(a ...interface{}) string {
	panic("stub")
}
func (c *ConfigState) convertArgs(args []interface{}) (formatters []interface{}) {
	panic("stub")
}
func NewDefaultConfig() *ConfigState {
	panic("stub")
}
