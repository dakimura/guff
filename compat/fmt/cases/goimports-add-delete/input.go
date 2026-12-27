package p

import (
	// io doc
	"io" // io trailing

	"encoding/xml" // xml trailing
	"net/url"

	"time"
)

var (
	_ = json.Marshal
	_ = url.Parse
	_ = http.Get
	_ = time.Now
)
