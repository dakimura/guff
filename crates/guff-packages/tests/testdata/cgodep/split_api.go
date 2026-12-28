package split

// Box has a C field, by way of the alias.
type Box struct{ N cint }

// Open makes a Box.
func Open() (*Box, error) { return &Box{}, nil }
