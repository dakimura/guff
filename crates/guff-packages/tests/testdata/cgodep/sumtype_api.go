package sumtype

// Shape is a Circle or a Square.
//
//sumtype:decl
type Shape interface{ sealed() }

// Circle is a Shape.
type Circle struct{}

func (Circle) sealed() {}

// Square is a Shape.
type Square struct{}

func (Square) sealed() {}
