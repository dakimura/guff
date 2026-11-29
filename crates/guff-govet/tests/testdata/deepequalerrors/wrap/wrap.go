package wrap

import "reflect"

var DeepEqual = reflect.DeepEqual

func Equal(a, b any) bool { return reflect.DeepEqual(a, b) } // any, not error
