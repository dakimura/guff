// Ignoring a type ignores the fields of the struct behind it.
package ignored

// ig1

//lint:ignore U1000 why
type BIg1 AIg1

type AIg1 struct{ x, y int }

// ig2

//lint:ignore U1000 why
type BIg2 = AIg2

type AIg2 struct{ x, y int }

// ig3

//lint:ignore U1000 why
type BIg3 = struct{ x, y int }

// ig4

//lint:ignore U1000 why
type BIg4 = struct {
	x int
	y int
}

// ig5

//lint:ignore U1000 why
type BIg5 = AIg5[int]

type AIg5[P any] struct{ x, y P }

// ig6

//lint:ignore U1000 why
type BIg6 *AIg6

type AIg6 struct{ x, y int }

// ig7

//lint:ignore U1000 why
type BIg7 struct {
	in struct{ q int }
	l  leafIg7
}

type leafIg7 struct{ z int }
