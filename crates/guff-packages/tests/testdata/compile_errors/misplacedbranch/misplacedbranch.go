// Package misplacedbranch has unlabeled branches in the wrong place.
package misplacedbranch

func f(b bool, v any, c chan int) {
	break
	continue
	if b {
		break
	}
	switch {
	case b:
		continue
	case !b:
		if b {
			fallthrough
		}
	default:
		fallthrough
	}
	switch {
	case b:
		fallthrough
		b = false
	case !b:
		fallthrough
		;
	default:
	}
}

func g(b bool, v any, c chan int) {
	switch v.(type) {
	case int:
		fallthrough
	default:
	}
	select {
	case <-c:
		fallthrough
	default:
		break
	}
	for {
		func() {
			break
		}()
		fallthrough
	}
}
