package objx

import (
	"regexp"
)

const (
	PathSeparator          string = "."
	arrayAccessRegexString        = `^(.+)\[([0-9]+)\]$`
	mapAccessRegexString          = `^([^\[]*)\[([^\]]+)\](.*)$`
)

var arrayAccessRegex = regexp.MustCompile(arrayAccessRegexString)
var mapAccessRegex = regexp.MustCompile(mapAccessRegexString)

func (m Map) Get(selector string) *Value {
	panic("stub")
}
func (m Map) Set(selector string, value interface{}) Map {
	panic("stub")
}
func getIndex(s string) (int, string) {
	panic("stub")
}
func getKey(s string) (string, string) {
	panic("stub")
}
func access(current interface{}, selector string, value interface{}, isSet bool) interface{} {
	panic("stub")
}
func interSlice(slice interface{}) ([]interface{}, bool) {
	panic("stub")
}
