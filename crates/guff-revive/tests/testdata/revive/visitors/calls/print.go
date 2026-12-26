package calls

import "os"

func usePrint() {
	println("a", 1)
	print()
	println()
	work(func() { println("nested") })
	func() { println("called") }()
	defer println("deferred")
	os.Stdout.Sync()
}
