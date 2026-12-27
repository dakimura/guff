package p

import (
	// io doc
	// io trailing

	// xml trailing
	"encoding/json"
	"net/http"
	"net/url"

	"time"
)

var (
	_ = json.Marshal
	_ = url.Parse
	_ = http.Get
	_ = time.Now
)
