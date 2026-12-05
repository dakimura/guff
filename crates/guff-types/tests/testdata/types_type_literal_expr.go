package p

type T struct{ f int }

func f(...int) {}

func _() {
	var s []int
	var m map[int]int
	var ch chan int
	_, _, _ = s, m, ch

	// plain expression positions
	_ = []int
	_ = [3]int
	_ = [...]int
	_ = map[string]int
	_ = chan int
	_ = <-chan int
	_ = chan<- int
	_ = func()
	_ = func(int) string
	_ = struct{}
	_ = struct{ x int }
	_ = interface{}
	_ = interface{ m() }
	_ = any
	x := []int
	var y = map[int]int
	_, _ = x, y

	// statements and operators
	if b := []bool; b == nil {
	}
	ch <- chan int
	ch <- 1
	_ = []int + 1
	_ = 1 + []int
	_ = -[]int
	_ = !struct{}
	_ = []int == nil
	f([]int)
	f(1, []int)
	f([]int...)
	_ = s[[]int]
	_ = m[map[int]int]
	_ = []int{}[[]int]
	_ = s[:[]int]
	for range s[:[]int] {
	}
	return
}

func _() []int { return []int }

func _() (int, []int) { return 1, []int }

// broken element types
func _() {
	_ = []undefined
	_ = map[undefined]int
	_ = chan undefined
	_ = func(undefined)
	_ = struct{ x undefined }
	_ = [-1]int
	_ = [undefined]int
}

// valid neighbours
func _() {
	_ = []int{}
	_ = []int(nil)
	_ = map[int]int(nil)
	_ = (chan int)(nil)
	_ = func()(nil)
	_ = interface{}(1)
	_ = struct{}{}
	_ = new([]int)
	_ = make([]int, 1)
	_ = make(map[int]int)
	_ = len([3]int{})
	var _ = [2]T{}
	_ = func() {}
	_ = (*[]int)(nil)
}

// length before element type
var _ [undefinedLen]undefinedElem
var _ [...]undefinedElem
var _ [-1][...]int
type _ [undefinedLen][]undefinedElem

func _() {
	_ = [undefinedLen]undefinedElem
	_ = [...]undefinedElem{}
	_ = [2][...]int{}
}

// a broken type literal is still a type: one diagnostic, no "is not an
// expression", and nothing reported twice
type P *int

type G[T ~int] int

func _() {
	_ = new([-1]int)
	_ = new([...]int)
	_ = new([-1]struct{ P })
	_ = [-1]int(nil)
	_ = ([-1]int)(nil)
	_ = [...]int(nil)
	_ = [-1]struct{ P }(nil)
	_ = [func() int { return undef }()]int(nil)
	_ = [-1]G[string](nil)
	_ = new([-1]G[string])
	_ = [-1]int{}
}
