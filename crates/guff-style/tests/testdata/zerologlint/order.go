// Eight findings of one check. Upstream ranges over a map to report them; guff
// must return them in the order they stand here (`findings_come_in_source_order`).
package order

import "github.com/rs/zerolog/log"

func fA() {
	log.Info()
}

func fB() {
	log.Info()
}

func fC() {
	log.Info()
}

func fD() {
	log.Info()
}

func fE() {
	log.Info()
}

func fF() {
	log.Info()
}

func fG() {
	log.Info()
}

func fH() {
	log.Info()
}
