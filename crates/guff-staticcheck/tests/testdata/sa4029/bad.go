package main
import "sort"
func main() {
    x := []string{"b", "a"}
    x = sort.StringSlice(x)
    // One fix Message per alternative: sort.Ints, sort.Float64s.
    y := []int{2, 1}
    y = sort.IntSlice(y)
    z := []float64{2, 1}
    z = sort.Float64Slice(z)
}
