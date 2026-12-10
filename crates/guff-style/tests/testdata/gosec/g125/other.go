package p

import "net/url"

const otherFileConst = "c"

var otherFileVar = "v"

var otherFileURL = &url.URL{Scheme: "https", Host: "example.com"}

func otherFileFunc() *url.URL { return otherFileURL }
