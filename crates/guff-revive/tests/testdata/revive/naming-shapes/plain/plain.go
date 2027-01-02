// Package plain has cgo export comments in a file without import "C".
package plain

//export direct_name
func direct_name(this_param int) (out_value int) { return this_param }

// middle_line is described first.
//
//export middle_line
//
// And then more.
func middle_line() {}

/*
Block comments count line by line.
//export block_line
*/
func block_line() {}

/*
  //export indented_line
*/
func indented_line() {}

//export two_names
//export other_name
func other_name() {}

//export wrong_name
func right_name() {}

//export trailing_space 
func trailing_space() {}

//export trailing_word yes
func trailing_word() {}

// export spaced_out
func spaced_out() {}

//export detached_doc

func detached_doc() {}

type recv struct{}

//export on_method
func (recv) on_method(bad_param int) {}

//export Exported_name
func Exported_name() {}

//export Été_name
func Été_name() {}

//export été_name
func été_name() {}

func body_comment() {
	//export body_comment
}

func line_comment() {} //export line_comment

/* lead */ //export after_block
func after_block() {}

//export  double_space
func double_space() {}

//export generic_name
func generic_name[T any](in_value T) {}

//export ALL_CAPS
func ALL_CAPS() {}

//export _under_score
func _under_score() {}

//export prefix_name_longer
func prefix_name() {}


//export this_var
var this_var int

//export this_type
type this_type int
