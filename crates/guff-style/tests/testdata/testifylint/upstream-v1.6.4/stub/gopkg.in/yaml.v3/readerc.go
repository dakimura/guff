package yaml

func yaml_parser_set_reader_error(parser *yaml_parser_t, problem string, offset int, value int) bool {
	panic("stub")
}

const (
	bom_UTF8    = "\xef\xbb\xbf"
	bom_UTF16LE = "\xff\xfe"
	bom_UTF16BE = "\xfe\xff"
)

func yaml_parser_determine_encoding(parser *yaml_parser_t) bool {
	panic("stub")
}
func yaml_parser_update_raw_buffer(parser *yaml_parser_t) bool {
	panic("stub")
}
func yaml_parser_update_buffer(parser *yaml_parser_t, length int) bool {
	panic("stub")
}
