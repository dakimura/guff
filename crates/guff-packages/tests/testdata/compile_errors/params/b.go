package a

func lastConstraint[P any, Q]() {}

func noConstraint[P, Q]() {}

func noName[[]int]() {}

func pointer[P *int, *Q]() {}

type list[P, Q] struct{}

type mixed[P any, *Q] struct{}

type valid[P, Q any, R ~[]P] struct{}
