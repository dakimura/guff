package main

import "fmt"

func main() {
	s := make([]int, 0)
	if len(s) == 3 {
	} else {
		fmt.Println(s[:3:3])
	}
}
