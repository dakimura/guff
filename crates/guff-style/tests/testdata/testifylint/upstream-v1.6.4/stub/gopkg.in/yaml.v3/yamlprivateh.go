package yaml

const (
	input_raw_buffer_size  = 512
	input_buffer_size      = input_raw_buffer_size * 3
	output_buffer_size     = 128
	output_raw_buffer_size = (output_buffer_size*2 + 2)
	initial_stack_size     = 16
	initial_queue_size     = 16
	initial_string_size    = 16
)

func is_alpha(b []byte, i int) bool {
	panic("stub")
}
func is_digit(b []byte, i int) bool {
	panic("stub")
}
func as_digit(b []byte, i int) int {
	panic("stub")
}
func is_hex(b []byte, i int) bool {
	panic("stub")
}
func as_hex(b []byte, i int) int {
	panic("stub")
}
func is_ascii(b []byte, i int) bool {
	panic("stub")
}
func is_printable(b []byte, i int) bool {
	panic("stub")
}
func is_z(b []byte, i int) bool {
	panic("stub")
}
func is_bom(b []byte, i int) bool {
	panic("stub")
}
func is_space(b []byte, i int) bool {
	panic("stub")
}
func is_tab(b []byte, i int) bool {
	panic("stub")
}
func is_blank(b []byte, i int) bool {
	panic("stub")
}
func is_break(b []byte, i int) bool {
	panic("stub")
}
func is_crlf(b []byte, i int) bool {
	panic("stub")
}
func is_breakz(b []byte, i int) bool {
	panic("stub")
}
func is_spacez(b []byte, i int) bool {
	panic("stub")
}
func is_blankz(b []byte, i int) bool {
	panic("stub")
}
func width(b byte) int {
	panic("stub")
}
