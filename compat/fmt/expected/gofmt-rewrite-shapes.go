// Package p has comments everywhere.
package p

import (
	"example.com/anew" // moves up when sorted
	"example.com/pkg"
)

type box[T any] struct {
	m map[string]any // trailing, outside the match
	f func(any) (any, error)
	c chan any
	// doc of an embedded field
	newName
	empty any
	kept  interface{ M() }
	h     struct{ H interface{ Serve() } }
}

type newName struct{ limit int }

var v = []any{any(1), map[any]any{}}

func (o *newName) get(limit int) any {
	go pkg.New(2, nil, 1)
	defer pkg.New(3, nil, pkg.New(2, nil, 1))
	x := pkg.New(

		2, nil,
		1)

	if true || cfg.Limit == o.limit {
		spreadAll(x)
		spread(x)
	}
limit:
	for {
		break limit
	}
	switch y := x.(type) {
	case any, []any:
		return y
	}
	return (&box[any]{
		c: nil,
	}).view(), newName{}, true
}
