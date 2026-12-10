package main

import "fmt"

func main() {
	s := []int{}
	s = append(s, 10)

	s2 := []int{10}
	if len(s) == 3 {
		fmt.Println(s2[6])
	}
}
