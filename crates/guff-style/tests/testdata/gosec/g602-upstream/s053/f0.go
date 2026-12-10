package main
func main() {
	var arr [8]int
	for i := range arr {
		_ = arr[i+1]
	}
}
