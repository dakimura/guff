// Eight findings of one check. Upstream ranges over a map to report them; guff
// must return them in the order they stand here (`findings_come_in_source_order`).
package order

import "sync/atomic"

func fA() {
	var xA int32
	atomic.AddInt32(&xA, 1)
}

func fB() {
	var xB int32
	atomic.AddInt32(&xB, 1)
}

func fC() {
	var xC int32
	atomic.AddInt32(&xC, 1)
}

func fD() {
	var xD int32
	atomic.AddInt32(&xD, 1)
}

func fE() {
	var xE int32
	atomic.AddInt32(&xE, 1)
}

func fF() {
	var xF int32
	atomic.AddInt32(&xF, 1)
}

func fG() {
	var xG int32
	atomic.AddInt32(&xG, 1)
}

func fH() {
	var xH int32
	atomic.AddInt32(&xH, 1)
}
