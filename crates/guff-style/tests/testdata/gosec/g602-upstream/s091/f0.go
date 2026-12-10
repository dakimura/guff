package main

import "fmt"

func main() {
	s := make([]int, 0)
	if len(s) < 3 {
		return
	}
	fmt.Println(s[2])
}
