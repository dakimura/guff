package main

import "fmt"

func main() {
	var s []int
	s = append(s, 10)
	if len(s) >= 3 {
		fmt.Println(s[6])
	}
}
