package objx

import (
	"net/url"
)

const SignatureSeparator = "_"

var urlValuesSliceKeySuffix = "[]"

const (
	URLValuesSliceKeySuffixEmpty = ""
	URLValuesSliceKeySuffixArray = "[]"
	URLValuesSliceKeySuffixIndex = "[i]"
)

func SetURLValuesSliceKeySuffix(s string) error {
	panic("stub")
}
func (m Map) JSON() (string, error) {
	panic("stub")
}
func cleanUpInterfaceArray(in []interface{}) []interface{} {
	panic("stub")
}
func cleanUpInterfaceMap(in map[interface{}]interface{}) Map {
	panic("stub")
}
func cleanUpStringMap(in map[string]interface{}) Map {
	panic("stub")
}
func cleanUpMSIArray(in []map[string]interface{}) []Map {
	panic("stub")
}
func cleanUpMapArray(in []Map) []Map {
	panic("stub")
}
func cleanUp(v interface{}) interface{} {
	panic("stub")
}
func (m Map) MustJSON() string {
	panic("stub")
}
func (m Map) Base64() (string, error) {
	panic("stub")
}
func (m Map) MustBase64() string {
	panic("stub")
}
func (m Map) SignedBase64(key string) (string, error) {
	panic("stub")
}
func (m Map) MustSignedBase64(key string) string {
	panic("stub")
}
func (m Map) URLValues() url.Values {
	panic("stub")
}
func (m Map) parseURLValues(queryMap Map, vals url.Values, key string) {
	panic("stub")
}
func (m Map) URLQuery() (string, error) {
	panic("stub")
}
