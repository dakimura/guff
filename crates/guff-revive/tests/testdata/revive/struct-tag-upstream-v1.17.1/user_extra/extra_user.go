package fixtures

// User-defined options and omitted keys beyond revive's testdata (guff extra).

type userShapes struct {
	A int    `asn1:"myAsn,tag:1"`
	B int    `asn1:"tag:1,other"`
	C int    `protobuf:"varint,1,name=c,myProto,myProto"`
	D int    `protobuf:"varint,2,name=d,myProto=3"`
	E string `validate:"myLHS=3,min=1"`
	F string `validate:"myLHS|email"`
	G string `validate:"nope|myLHS"`
	H string `yaml:"h,myYaml"`
	I string `xml:"i,myXML"`
	J string `json:"j,unknown"`
	k string `json:"k"`
	l string `cbor:"l"`
	M string `cbor:"m,myCbor"`
	N string `cbor:"n,"`
	O string `properties:"x"`
	P string `spanner:"p,"`
	Q string `json:"j"`
}

type omittedDupNames struct {
	A string `json:"a"`
	B string `json:"a" yaml:"x,bad"`
}
