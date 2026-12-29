package tagliatelleorder

// Every finding of a field is on its tag, and `uniq-by-line` keeps the first:
// the one of `extended-rules`, wherever its key stands in the tag and in the
// alphabet.
type payload struct {
	KeyLast  string `json:"KeyLast" yaml:"KeyLast"`
	KeyFirst string `yaml:"KeyFirst" json:"KeyFirst"`
	OnlyJSON string `json:"OnlyJSON" yaml:"only_json"`
	OnlyYAML string `json:"onlyYaml" yaml:"OnlyYAML"`
	Neither  string `json:"neither" yaml:"neither"`
}
