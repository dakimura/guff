package lined

/*line c.go:10:5*/
// Wrong: the doc of C — after a /*line*/ that also moves the column.
func C() {
	//nospace comment
	// fmt.Println("commented out code here")
}

// CT is not the doc of T3.
type T3 int

// CV is not the doc of V3.
var V3 = 1
