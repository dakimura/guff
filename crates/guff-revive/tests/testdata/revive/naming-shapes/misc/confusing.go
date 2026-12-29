// Package misc has names that differ only by case.
package misc

//export doIt
func doIt() {}

func doit() {}

func doiT() {}

func sendIt() {}

//export sendit
func sendit() {}

func sendiT() {}

//export RunIt
func RunIt() {}

func runIt() {}

//export wrongName
func readIt() {}

func readit() {}

type recv struct{}

//export goIt
func (recv) goIt() {}

func (recv) goit() {}

func été() {}

func éTÉ() {}

func ß() {}

func SS() {}

func local() {
	type inner struct {
		aa int
		aA int
	}
	_ = func() {
		type deeper struct{ bb, bB int }
	}
}

type outer struct {
	nested struct{ cc, cC int }
	é, É   int
}

func _cgo_thing() {}

func runtime_throw() {}

func _Cfunc_a_b(_cgo_param int) {}
