package main

import "fmt"

func main() {
	s := make([]int, 0)
	if 3 == len(s) {
		fmt.Println(s[:3])
	}
}
