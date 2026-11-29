package ut

import (
	"testing"
	"unsafe"
)

func TestW(t *testing.T) {
	var s S
	s.F = 2
	_ = unsafe.Sizeof(s)
}
