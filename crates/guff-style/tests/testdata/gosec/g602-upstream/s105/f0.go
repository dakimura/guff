package main

import "fmt"

func main() {
	s := []int{}
	s = append(s, 10)
	if len(s) >= 3 {
		fmt.Println(s[6])
	}
}
