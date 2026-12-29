// Eight findings of each kind. Upstream ranges over a map to report them; guff
// must return them in the order they stand here (`findings_come_in_source_order`).
package order

import (
	"context"

	"github.com/ClickHouse/clickhouse-go/v2/lib/driver"
)

var conn driver.Conn
var ctx = context.Background()

func rows() {
	rowsA, _ := conn.Query(ctx, "SELECT 1")
	for rowsA.Next() {
	}
	rowsB, _ := conn.Query(ctx, "SELECT 1")
	for rowsB.Next() {
	}
	rowsC, _ := conn.Query(ctx, "SELECT 1")
	for rowsC.Next() {
	}
	rowsD, _ := conn.Query(ctx, "SELECT 1")
	for rowsD.Next() {
	}
	rowsE, _ := conn.Query(ctx, "SELECT 1")
	for rowsE.Next() {
	}
	rowsF, _ := conn.Query(ctx, "SELECT 1")
	for rowsF.Next() {
	}
	rowsG, _ := conn.Query(ctx, "SELECT 1")
	for rowsG.Next() {
	}
	rowsH, _ := conn.Query(ctx, "SELECT 1")
	for rowsH.Next() {
	}
}

func batches() {
	batchA, _ := conn.PrepareBatch(ctx, "INSERT INTO t")
	_ = batchA.Send()
	batchB, _ := conn.PrepareBatch(ctx, "INSERT INTO t")
	_ = batchB.Send()
	batchC, _ := conn.PrepareBatch(ctx, "INSERT INTO t")
	_ = batchC.Send()
	batchD, _ := conn.PrepareBatch(ctx, "INSERT INTO t")
	_ = batchD.Send()
	batchE, _ := conn.PrepareBatch(ctx, "INSERT INTO t")
	_ = batchE.Send()
	batchF, _ := conn.PrepareBatch(ctx, "INSERT INTO t")
	_ = batchF.Send()
	batchG, _ := conn.PrepareBatch(ctx, "INSERT INTO t")
	_ = batchG.Send()
	batchH, _ := conn.PrepareBatch(ctx, "INSERT INTO t")
	_ = batchH.Send()
}
