package main

import "fmt"

func f(other []int) {
	s := []int{}
	s = append(s, other...)
	fmt.Println(s[6])
}

func main() {
	f([]int{1, 2, 3})
}
