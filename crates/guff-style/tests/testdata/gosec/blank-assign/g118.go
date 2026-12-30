package dbg

import (
	"context"
	"net/http"
	"time"
)

func lastErr(ctx context.Context, u string) {
	var last error
	for {
		_ = last
		_, last = http.Get(u)
	}
}

func lastErrRead(ctx context.Context, u string) {
	var last error
	for {
		if last != nil {
			println(last.Error())
		}
		_, last = http.Get(u)
	}
}

func counter(ctx context.Context, u string) {
	n := 0
	for {
		_ = n
		n++
		_, _ = http.Get(u)
	}
}

func twoVars(ctx context.Context, u string) {
	var a, b error
	for {
		_, _ = a, b
		_, a = http.Get(u)
		b = a
	}
}

func param(ctx context.Context, u string) {
	for {
		_ = u
		_, _ = http.Get(u)
		u = u + "x"
	}
}

func sleeper(ctx context.Context) {
	d := time.Second
	for {
		_ = d
		time.Sleep(d)
		d *= 2
	}
}

func unusedLoopVar(ctx context.Context, u string) {
	var last error
	for {
		time.Sleep(time.Second)
		_ = last
		_, last = http.Get(u)
	}
}
