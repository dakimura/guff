package main

import "fmt"

func main() {
	s := make([]int, 0)
	if len(s) == 3 {
	} else {
		if len(s) == 1 {
			fmt.Println(s[1])
		}
	}
}
