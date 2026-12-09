package issues

import (
	"encoding/json"
	"encoding/json/jsontext"
	jsonv2 "encoding/json/v2"
	"io"
	"strings"
)

func v1Token(r io.Reader) {
	dec := json.NewDecoder(r)
	for {
		_, err := dec.Token()
		if err == io.EOF { // not reported (allowlisted)
			return
		}
		if err != nil {
			return
		}
	}
}

func v2Token(r io.Reader) {
	dec := jsontext.NewDecoder(r)
	for {
		_, err := dec.ReadToken()
		if err == io.EOF { // reported
			return
		}
		if err != nil {
			return
		}
	}
}

func v2Value(r io.Reader) {
	dec := jsontext.NewDecoder(r)
	for {
		_, err := dec.ReadValue()
		if err == io.EOF { // reported
			return
		}
		if err != nil {
			return
		}
	}
}

func v2Decode(r io.Reader) {
	dec := jsontext.NewDecoder(r)
	for {
		var v any
		err := jsonv2.UnmarshalDecode(dec, &v)
		if err == io.EOF { // reported
			return
		}
		if err != nil {
			return
		}
	}
}

func issue117() {
	v1Token(strings.NewReader("{}"))
	v2Token(strings.NewReader("{}"))
	v2Value(strings.NewReader("{}"))
	v2Decode(strings.NewReader("{}"))
}
