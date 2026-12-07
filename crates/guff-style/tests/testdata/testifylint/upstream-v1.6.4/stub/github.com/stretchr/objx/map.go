package objx

type MSIConvertable interface{ MSI() map[string]interface{} }
type Map map[string]interface{}

func (m Map) Value() *Value {
	panic("stub")
}

var Nil = New(nil)

func New(data interface{}) Map {
	panic("stub")
}
func MSI(keyAndValuePairs ...interface{}) Map {
	panic("stub")
}
func MustFromJSON(jsonString string) Map {
	panic("stub")
}
func MustFromJSONSlice(jsonString string) []Map {
	panic("stub")
}
func FromJSON(jsonString string) (Map, error) {
	panic("stub")
}
func FromJSONSlice(jsonString string) ([]Map, error) {
	panic("stub")
}
func FromBase64(base64String string) (Map, error) {
	panic("stub")
}
func MustFromBase64(base64String string) Map {
	panic("stub")
}
func FromSignedBase64(base64String, key string) (Map, error) {
	panic("stub")
}
func MustFromSignedBase64(base64String, key string) Map {
	panic("stub")
}
func FromURLQuery(query string) (Map, error) {
	panic("stub")
}
func MustFromURLQuery(query string) Map {
	panic("stub")
}
