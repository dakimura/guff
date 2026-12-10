package main

import "fmt"

func main() {
	s := []int{1}
	t := append(s)
	fmt.Println(t[3])
}
