package aliasimp

import r "reflect"

func f(e error) bool {
	return r.DeepEqual(e, e) // renamed import still imports reflect
}
