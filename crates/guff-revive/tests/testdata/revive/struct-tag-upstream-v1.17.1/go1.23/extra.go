package fixtures

import "time"

// Shapes not in revive's testdata (guff extra).

type parseShapes struct {
	Interp  string "json:\"interp\""
	Spaces  string ` `
	Empty   string ``
	empty   string ``
	BadEsc  string `json:"a\q"`
	NoQuote string `json:a`
	NoColon string `json "a"`
	TwoTags string `json:"two" xml:"two,attr"   yaml:"two,flow"`
	Unicode string `jsön:"x,whatever"`
}

type unexportedShapes struct {
	_     int `json:"blank"`
	a, b  int `json:"ab"`
	c     int `json:"-"`
	Ä     int `json:"umlaut"`
	ä     int `json:"lumlaut"`
	_struct int `json:"s"`
}

type asn1Shapes struct {
	A int    `asn1:"tag:1,explicit"`
	B int    `asn1:"tag:1"`
	C int    `asn1:"tag:x"`
	D int    `asn1:"default:abc"`
	E int    `asn1:"default:12,optional"`
	F string `asn1:"utf8,unknown"`
	G string `asn1:""`
	H string `asn1:"set,omitempty"`
	I string `asn1:"application,tag:2,generalized,ia5"`
	J int    `asn1:"tag:+3" protobuf:"varint,1,opt,name=j"`
	K int    `asn1:"tag:4" protobuf:"varint,4,opt,name=k" cbor:"4,keyasint"`
	L int    `protobuf:"varint,3,opt,name=j"`
	M int    `protobuf:"varint,5,opt,name=m,unknown"`
	N int    `protobuf:"varint,6,opt,name=n,7"`
	O int    `protobuf:"varint,7,opt"`
	P int    `protobuf:"varint,8,name=p,proto3,proto3"`
	Q int    `protobuf:",8,name=q"`
	R int    `protobuf:"-,9"`
}

type cborShapes struct {
	A int    `cbor:"x" json:"x"`
	B int    `cbor:"x"`
	C int    `json:"y" cbor:"json:y"`
	D int    `cbor:"-5,keyasint"`
	E int    `cbor:"-5,keyasint"`
	F int    `cbor:"07"`
	G int    `cbor:",toarray,omitempty"`
	H int    `cbor:""`
	I int    `cbor:"i,"`
	J int    `cbor:"+1"`
}

type codecShapes struct {
	_struct bool `codec:",omitempty,toarray"`
	A       int  `codec:"a,omitempty"`
	B       int  `codec:"b,int"`
	C       int  `codec:"a"`
	D       int  `codec:"-,-"`
	E       int  `codec:"e,toarray"`
}

type codecNoStruct struct {
	_struct bool `json:"s"`
	a       int  `codec:"x"`
}

type validateShapes struct {
	A string `validate:""`
	B string `validate:"required,email|url"`
	C string `validate:"required,email|nope"`
	D string `validate:"oneof=a b,min=1"`
	E string `validate:"foo=1"`
	F []string `validate:"dive,keys,min=1,endkeys,required"`
	G []string `validate:"dive,keys,endkeys,keys"`
	H string `validate:" email | url "`
	I string `validate:"required,"`
	J string `validate:"keys"`
	K string `validate:"omitempty,max=10|min=2"`
}

type propertiesShapes struct {
	A int        `properties:"default=abc"`
	B int        `properties:"default=+5"`
	C float64    `properties:"default=inf"`
	D float64    `properties:"default=0x1p-2"`
	E float64    `properties:"default=1_000"`
	F int        `properties:"default=0x10"`
	G *time.Time `properties:"layout=2006"`
	H time.Time  `properties:"name,layout=2006,default= "`
	I bool       `properties:"default=True"`
	J int        `properties:","`
	K int        `properties:"k"`
	L string     `properties:"x=1,x=2"`
}

type defaultShapes struct {
	A int     `default:"+5"`
	B int     `default:"1_000"`
	C float64 `default:"NaN"`
	D bool    `default:"1"`
	E *int    `default:"x"`
	F []int   `default:"x"`
	G int     `default:"9223372036854775808"`
	H uint    `default:"x"`
}

type miscShapes struct {
	A string `required:""`
	B string `toml:"b,omitempty,inline"`
	C string `url:"c,comma,comma"`
	D string `url:"d,unix,brackets,space,int"`
	E string `json:"-,omitempty"`
	F string `xml:"-,attr,omitempty"`
	G string `json:"g,omitzero"`
	H string `bson:"h" bson:"h"`
	I string `spanner:"i"`
	J string `spanner:"i"`
	K string `yaml:"k" json:"k" xml:"k"`
	L string `yaml:"k"`
	M string `datastore:",noindex,flatten"`
	N string `mapstructure:",squash,reminder"`
	O string `unknownkey:"x,y,z"`
	P string `json:"p,,omitempty"`
}

type nestedOuter struct {
	A int `json:"a"`
	In struct {
		A int `json:"a"`
		b int `json:"b"`
	} `json:"in"`
	B int `json:"a"`
}

func local() {
	type localT struct {
		A int `json:"a"`
		B int `json:"a,unknown"`
	}
	_ = struct {
		X int `yaml:"x,bad"`
	}{}
}
