package testonly

import (
	"reflect"
	"testing"
)

func TestErr(t *testing.T) {
	if !reflect.DeepEqual(Err(), Err()) {
		t.Fatal("differ")
	}
}
