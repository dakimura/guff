package objx

type Value struct{ data interface{} }

func (v *Value) Data() interface{} {
	panic("stub")
}
func (v *Value) String() string {
	panic("stub")
}
func (v *Value) StringSlice(optionalDefault ...[]string) []string {
	panic("stub")
}
