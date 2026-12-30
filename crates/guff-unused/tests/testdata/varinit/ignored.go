// U1000 directives over and inside an initializer.
package ignored

type leaf1 int
type leaf2 int
type leaf3 struct{ q int }

var F1 = func() {
	//lint:ignore U1000 kept
	type gone leaf1
	type gone2 int //lint:ignore U1000 kept
	//lint:ignore U1000 kept
	const dead = 1
	type gone3 int
}

//lint:ignore U1000 kept
var dead2 = func() {
	type gone leaf2
}

func dead3() {
	//lint:ignore U1000 kept
	type _ leaf3
}

var dead4 = func() {
	//lint:ignore U1000 kept
	type gone struct{ l leaf3 }
}
