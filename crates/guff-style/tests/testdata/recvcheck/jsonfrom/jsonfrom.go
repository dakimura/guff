package jsonfrom

// recvcheck v0.3.2 (golangci-lint 2.16.0) adds `*.UnmarshalJSONFrom`
// (encoding/json/v2) to the built-in exclusions; `MarshalJSONTo` is not
// excluded.

type jsonEncoder struct{}

type jsonDecoder struct{}

// Value MarshalJSONTo + pointer UnmarshalJSONFrom: silent by default,
// reported with disable-builtin.
type V2 struct{}

func (v V2) MarshalJSONTo(e *jsonEncoder) error { return nil }

func (v *V2) UnmarshalJSONFrom(d *jsonDecoder) error { return nil }

// Value UnmarshalJSONFrom only beside a pointer method: excluded either way
// round, so silent by default.
type ValFrom struct{}

func (v ValFrom) UnmarshalJSONFrom(d *jsonDecoder) error { return nil }

func (v *ValFrom) Set() {}

// MarshalJSONTo is not excluded: a pointer MarshalJSONTo beside a value
// method is still a mix.
type PtrTo struct{}

func (p *PtrTo) MarshalJSONTo(e *jsonEncoder) error { return nil }

func (p PtrTo) Get() int { return 0 }

// Pointer UnmarshalJSONFrom beside value and pointer methods: still a mix.
type Mixed struct{}

func (m *Mixed) UnmarshalJSONFrom(d *jsonDecoder) error { return nil }

func (m Mixed) Get() int { return 0 }

func (m *Mixed) Set() {}
