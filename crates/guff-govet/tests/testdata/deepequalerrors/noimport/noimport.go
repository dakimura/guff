package noimport

import "example.com/deq/wrap"

// noimport does not import reflect directly, so the pass skips it.
func g(e error) bool {
	return wrap.Equal(e, e) || wrap.DeepEqual(e, e)
}
