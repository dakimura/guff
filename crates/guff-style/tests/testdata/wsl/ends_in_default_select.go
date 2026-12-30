package wsl

func EndsInDefaultSelect(c chan int) {
	select {
	case <-c:
		println(1)
	default:

		// nothing to do
	}
}
