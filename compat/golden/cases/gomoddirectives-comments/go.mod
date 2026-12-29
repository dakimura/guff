module example.com/gomoddirectives/comments

go 1.25

// A reason above.
retract v0.0.1

retract v0.0.2 // A reason behind.
retract v0.0.3 //
//
retract v0.0.4

// Not a reason: a blank line follows.

retract v0.0.5

// A reason for every line that has no comment of its own.
retract (
	v0.1.1
	// A reason inside.
	v0.1.2
	v0.1.3 // A reason behind.
	v0.1.4 //

	v0.1.5
	[v0.1.6, v0.1.7]
)

retract ( // Not a reason: it belongs to the parenthesis.
	v0.2.1
)

retract (
	v0.3.1

	// Not a reason either.

	v0.3.2
	// Nor is this.
) // Or this.

retract [v0.4.0, v0.4.1]
retract	v0.5.0
retract(
	v0.6.0
)
retract ()

replace "example.com/quoted" => example.com/z v1.2.3

replace	example.com/tab	=>	example.com/z	v1.2.3

replace (
	"example.com/local" v1.0.0 => "./not here"
)
