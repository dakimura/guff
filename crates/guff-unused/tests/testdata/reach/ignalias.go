package ignalias

type plain struct{ f int }

func (plain) quiet() {}

//lint:ignore U1000 kept through the alias
type plainAlias = plain

type gen[T any] struct{ f T }

func (gen[T]) quiet() {}

//lint:ignore U1000 kept through the alias
type genInt = gen[int]

type loud struct{ f int }

func (loud) quiet() {}

type loudAlias = loud
