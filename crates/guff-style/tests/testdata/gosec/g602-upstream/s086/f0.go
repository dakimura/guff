package main

import "fmt"

func check(n int) {
	s := make([]int, 0)
	if len(s) == 3 {
		fmt.Println(s[:3:n])
	}
}
