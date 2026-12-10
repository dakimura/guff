package main

import "fmt"

func main() {
	s := make([]int, 0)
	if len(s)-1 == 2 {
		fmt.Println(s[:3])
	}
}
