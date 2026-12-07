package yaml

func peek_token(parser *yaml_parser_t) *yaml_token_t {
	panic("stub")
}
func yaml_parser_unfold_comments(parser *yaml_parser_t, token *yaml_token_t) {
	panic("stub")
}
func skip_token(parser *yaml_parser_t) {
	panic("stub")
}
func yaml_parser_parse(parser *yaml_parser_t, event *yaml_event_t) bool {
	panic("stub")
}
func yaml_parser_set_parser_error(parser *yaml_parser_t, problem string, problem_mark yaml_mark_t) bool {
	panic("stub")
}
func yaml_parser_set_parser_error_context(parser *yaml_parser_t, context string, context_mark yaml_mark_t, problem string, problem_mark yaml_mark_t) bool {
	panic("stub")
}
func yaml_parser_state_machine(parser *yaml_parser_t, event *yaml_event_t) bool {
	panic("stub")
}
func yaml_parser_parse_stream_start(parser *yaml_parser_t, event *yaml_event_t) bool {
	panic("stub")
}
func yaml_parser_parse_document_start(parser *yaml_parser_t, event *yaml_event_t, implicit bool) bool {
	panic("stub")
}
func yaml_parser_parse_document_content(parser *yaml_parser_t, event *yaml_event_t) bool {
	panic("stub")
}
func yaml_parser_parse_document_end(parser *yaml_parser_t, event *yaml_event_t) bool {
	panic("stub")
}
func yaml_parser_set_event_comments(parser *yaml_parser_t, event *yaml_event_t) {
	panic("stub")
}
func yaml_parser_parse_node(parser *yaml_parser_t, event *yaml_event_t, block, indentless_sequence bool) bool {
	panic("stub")
}
func yaml_parser_parse_block_sequence_entry(parser *yaml_parser_t, event *yaml_event_t, first bool) bool {
	panic("stub")
}
func yaml_parser_parse_indentless_sequence_entry(parser *yaml_parser_t, event *yaml_event_t) bool {
	panic("stub")
}
func yaml_parser_split_stem_comment(parser *yaml_parser_t, stem_len int) {
	panic("stub")
}
func yaml_parser_parse_block_mapping_key(parser *yaml_parser_t, event *yaml_event_t, first bool) bool {
	panic("stub")
}
func yaml_parser_parse_block_mapping_value(parser *yaml_parser_t, event *yaml_event_t) bool {
	panic("stub")
}
func yaml_parser_parse_flow_sequence_entry(parser *yaml_parser_t, event *yaml_event_t, first bool) bool {
	panic("stub")
}
func yaml_parser_parse_flow_sequence_entry_mapping_key(parser *yaml_parser_t, event *yaml_event_t) bool {
	panic("stub")
}
func yaml_parser_parse_flow_sequence_entry_mapping_value(parser *yaml_parser_t, event *yaml_event_t) bool {
	panic("stub")
}
func yaml_parser_parse_flow_sequence_entry_mapping_end(parser *yaml_parser_t, event *yaml_event_t) bool {
	panic("stub")
}
func yaml_parser_parse_flow_mapping_key(parser *yaml_parser_t, event *yaml_event_t, first bool) bool {
	panic("stub")
}
func yaml_parser_parse_flow_mapping_value(parser *yaml_parser_t, event *yaml_event_t, empty bool) bool {
	panic("stub")
}
func yaml_parser_process_empty_scalar(parser *yaml_parser_t, event *yaml_event_t, mark yaml_mark_t) bool {
	panic("stub")
}

var default_tag_directives = []yaml_tag_directive_t{{[]byte("!"), []byte("!")}, {[]byte("!!"), []byte("tag:yaml.org,2002:")}}

func yaml_parser_process_directives(parser *yaml_parser_t, version_directive_ref **yaml_version_directive_t, tag_directives_ref *[]yaml_tag_directive_t) bool {
	panic("stub")
}
func yaml_parser_append_tag_directive(parser *yaml_parser_t, value yaml_tag_directive_t, allow_duplicates bool, mark yaml_mark_t) bool {
	panic("stub")
}
