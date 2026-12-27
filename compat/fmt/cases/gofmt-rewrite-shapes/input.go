// Package p has comments everywhere.
package p

import (
	"example.com/pkg"
	"example.com/old" // moves up when sorted
)

type box[T interface{}] struct {
	m map[string]interface{} // trailing, outside the match
	f func(interface{}) (interface{}, error)
	c chan interface{}
	// doc of an embedded field
	oldName
	empty interface{ /* dropped with the match */ }
	kept  interface{ M() }
	h     struct{ H Handler }
}

type oldName struct{ limit int }

var v = []interface{}{interface{}(1), map[interface{}]interface{}{}}

func (o *oldName) get(limit int) interface{} {
	go old(1, 2)
	defer old(old(1, 2), 3)
	x := old(
		1, // one
		2, // two
	)
	if o.limit == o.limit || limit == o.limit {
		spread(x...)
		spread(x)
	}
limit:
	for {
		break limit
	}
	switch y := x.(type) {
	case interface{}, []interface{}:
		return y
	}
	return (&box[interface{}]{
		c: nil,
	}).view(), oldName{}, true
}
