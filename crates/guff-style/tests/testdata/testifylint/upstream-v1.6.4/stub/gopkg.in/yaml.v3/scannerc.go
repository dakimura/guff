package yaml

func cache(parser *yaml_parser_t, length int) bool {
	panic("stub")
}
func skip(parser *yaml_parser_t) {
	panic("stub")
}
func skip_line(parser *yaml_parser_t) {
	panic("stub")
}
func read(parser *yaml_parser_t, s []byte) []byte {
	panic("stub")
}
func read_line(parser *yaml_parser_t, s []byte) []byte {
	panic("stub")
}
func yaml_parser_scan(parser *yaml_parser_t, token *yaml_token_t) bool {
	panic("stub")
}
func yaml_parser_set_scanner_error(parser *yaml_parser_t, context string, context_mark yaml_mark_t, problem string) bool {
	panic("stub")
}
func yaml_parser_set_scanner_tag_error(parser *yaml_parser_t, directive bool, context_mark yaml_mark_t, problem string) bool {
	panic("stub")
}
func trace(args ...interface{}) func() {
	panic("stub")
}
func yaml_parser_fetch_more_tokens(parser *yaml_parser_t) bool {
	panic("stub")
}
func yaml_parser_fetch_next_token(parser *yaml_parser_t) (ok bool) {
	panic("stub")
}
func yaml_simple_key_is_valid(parser *yaml_parser_t, simple_key *yaml_simple_key_t) (valid, ok bool) {
	panic("stub")
}
func yaml_parser_save_simple_key(parser *yaml_parser_t) bool {
	panic("stub")
}
func yaml_parser_remove_simple_key(parser *yaml_parser_t) bool {
	panic("stub")
}

const max_flow_level = 10000

func yaml_parser_increase_flow_level(parser *yaml_parser_t) bool {
	panic("stub")
}
func yaml_parser_decrease_flow_level(parser *yaml_parser_t) bool {
	panic("stub")
}

const max_indents = 10000

func yaml_parser_roll_indent(parser *yaml_parser_t, column, number int, typ yaml_token_type_t, mark yaml_mark_t) bool {
	panic("stub")
}
func yaml_parser_unroll_indent(parser *yaml_parser_t, column int, scan_mark yaml_mark_t) bool {
	panic("stub")
}
func yaml_parser_fetch_stream_start(parser *yaml_parser_t) bool {
	panic("stub")
}
func yaml_parser_fetch_stream_end(parser *yaml_parser_t) bool {
	panic("stub")
}
func yaml_parser_fetch_directive(parser *yaml_parser_t) bool {
	panic("stub")
}
func yaml_parser_fetch_document_indicator(parser *yaml_parser_t, typ yaml_token_type_t) bool {
	panic("stub")
}
func yaml_parser_fetch_flow_collection_start(parser *yaml_parser_t, typ yaml_token_type_t) bool {
	panic("stub")
}
func yaml_parser_fetch_flow_collection_end(parser *yaml_parser_t, typ yaml_token_type_t) bool {
	panic("stub")
}
func yaml_parser_fetch_flow_entry(parser *yaml_parser_t) bool {
	panic("stub")
}
func yaml_parser_fetch_block_entry(parser *yaml_parser_t) bool {
	panic("stub")
}
func yaml_parser_fetch_key(parser *yaml_parser_t) bool {
	panic("stub")
}
func yaml_parser_fetch_value(parser *yaml_parser_t) bool {
	panic("stub")
}
func yaml_parser_fetch_anchor(parser *yaml_parser_t, typ yaml_token_type_t) bool {
	panic("stub")
}
func yaml_parser_fetch_tag(parser *yaml_parser_t) bool {
	panic("stub")
}
func yaml_parser_fetch_block_scalar(parser *yaml_parser_t, literal bool) bool {
	panic("stub")
}
func yaml_parser_fetch_flow_scalar(parser *yaml_parser_t, single bool) bool {
	panic("stub")
}
func yaml_parser_fetch_plain_scalar(parser *yaml_parser_t) bool {
	panic("stub")
}
func yaml_parser_scan_to_next_token(parser *yaml_parser_t) bool {
	panic("stub")
}
func yaml_parser_scan_directive(parser *yaml_parser_t, token *yaml_token_t) bool {
	panic("stub")
}
func yaml_parser_scan_directive_name(parser *yaml_parser_t, start_mark yaml_mark_t, name *[]byte) bool {
	panic("stub")
}
func yaml_parser_scan_version_directive_value(parser *yaml_parser_t, start_mark yaml_mark_t, major, minor *int8) bool {
	panic("stub")
}

const max_number_length = 2

func yaml_parser_scan_version_directive_number(parser *yaml_parser_t, start_mark yaml_mark_t, number *int8) bool {
	panic("stub")
}
func yaml_parser_scan_tag_directive_value(parser *yaml_parser_t, start_mark yaml_mark_t, handle, prefix *[]byte) bool {
	panic("stub")
}
func yaml_parser_scan_anchor(parser *yaml_parser_t, token *yaml_token_t, typ yaml_token_type_t) bool {
	panic("stub")
}
func yaml_parser_scan_tag(parser *yaml_parser_t, token *yaml_token_t) bool {
	panic("stub")
}
func yaml_parser_scan_tag_handle(parser *yaml_parser_t, directive bool, start_mark yaml_mark_t, handle *[]byte) bool {
	panic("stub")
}
func yaml_parser_scan_tag_uri(parser *yaml_parser_t, directive bool, head []byte, start_mark yaml_mark_t, uri *[]byte) bool {
	panic("stub")
}
func yaml_parser_scan_uri_escapes(parser *yaml_parser_t, directive bool, start_mark yaml_mark_t, s *[]byte) bool {
	panic("stub")
}
func yaml_parser_scan_block_scalar(parser *yaml_parser_t, token *yaml_token_t, literal bool) bool {
	panic("stub")
}
func yaml_parser_scan_block_scalar_breaks(parser *yaml_parser_t, indent *int, breaks *[]byte, start_mark yaml_mark_t, end_mark *yaml_mark_t) bool {
	panic("stub")
}
func yaml_parser_scan_flow_scalar(parser *yaml_parser_t, token *yaml_token_t, single bool) bool {
	panic("stub")
}
func yaml_parser_scan_plain_scalar(parser *yaml_parser_t, token *yaml_token_t) bool {
	panic("stub")
}
func yaml_parser_scan_line_comment(parser *yaml_parser_t, token_mark yaml_mark_t) bool {
	panic("stub")
}
func yaml_parser_scan_comments(parser *yaml_parser_t, scan_mark yaml_mark_t) bool {
	panic("stub")
}
