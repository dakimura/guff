package yaml

func flush(emitter *yaml_emitter_t) bool {
	panic("stub")
}
func put(emitter *yaml_emitter_t, value byte) bool {
	panic("stub")
}
func put_break(emitter *yaml_emitter_t) bool {
	panic("stub")
}
func write(emitter *yaml_emitter_t, s []byte, i *int) bool {
	panic("stub")
}
func write_all(emitter *yaml_emitter_t, s []byte) bool {
	panic("stub")
}
func write_break(emitter *yaml_emitter_t, s []byte, i *int) bool {
	panic("stub")
}
func yaml_emitter_set_emitter_error(emitter *yaml_emitter_t, problem string) bool {
	panic("stub")
}
func yaml_emitter_emit(emitter *yaml_emitter_t, event *yaml_event_t) bool {
	panic("stub")
}
func yaml_emitter_need_more_events(emitter *yaml_emitter_t) bool {
	panic("stub")
}
func yaml_emitter_append_tag_directive(emitter *yaml_emitter_t, value *yaml_tag_directive_t, allow_duplicates bool) bool {
	panic("stub")
}
func yaml_emitter_increase_indent(emitter *yaml_emitter_t, flow, indentless bool) bool {
	panic("stub")
}
func yaml_emitter_state_machine(emitter *yaml_emitter_t, event *yaml_event_t) bool {
	panic("stub")
}
func yaml_emitter_emit_stream_start(emitter *yaml_emitter_t, event *yaml_event_t) bool {
	panic("stub")
}
func yaml_emitter_emit_document_start(emitter *yaml_emitter_t, event *yaml_event_t, first bool) bool {
	panic("stub")
}
func yaml_emitter_emit_document_content(emitter *yaml_emitter_t, event *yaml_event_t) bool {
	panic("stub")
}
func yaml_emitter_emit_document_end(emitter *yaml_emitter_t, event *yaml_event_t) bool {
	panic("stub")
}
func yaml_emitter_emit_flow_sequence_item(emitter *yaml_emitter_t, event *yaml_event_t, first, trail bool) bool {
	panic("stub")
}
func yaml_emitter_emit_flow_mapping_key(emitter *yaml_emitter_t, event *yaml_event_t, first, trail bool) bool {
	panic("stub")
}
func yaml_emitter_emit_flow_mapping_value(emitter *yaml_emitter_t, event *yaml_event_t, simple bool) bool {
	panic("stub")
}
func yaml_emitter_emit_block_sequence_item(emitter *yaml_emitter_t, event *yaml_event_t, first bool) bool {
	panic("stub")
}
func yaml_emitter_emit_block_mapping_key(emitter *yaml_emitter_t, event *yaml_event_t, first bool) bool {
	panic("stub")
}
func yaml_emitter_emit_block_mapping_value(emitter *yaml_emitter_t, event *yaml_event_t, simple bool) bool {
	panic("stub")
}
func yaml_emitter_silent_nil_event(emitter *yaml_emitter_t, event *yaml_event_t) bool {
	panic("stub")
}
func yaml_emitter_emit_node(emitter *yaml_emitter_t, event *yaml_event_t, root bool, sequence bool, mapping bool, simple_key bool) bool {
	panic("stub")
}
func yaml_emitter_emit_alias(emitter *yaml_emitter_t, event *yaml_event_t) bool {
	panic("stub")
}
func yaml_emitter_emit_scalar(emitter *yaml_emitter_t, event *yaml_event_t) bool {
	panic("stub")
}
func yaml_emitter_emit_sequence_start(emitter *yaml_emitter_t, event *yaml_event_t) bool {
	panic("stub")
}
func yaml_emitter_emit_mapping_start(emitter *yaml_emitter_t, event *yaml_event_t) bool {
	panic("stub")
}
func yaml_emitter_check_empty_document(emitter *yaml_emitter_t) bool {
	panic("stub")
}
func yaml_emitter_check_empty_sequence(emitter *yaml_emitter_t) bool {
	panic("stub")
}
func yaml_emitter_check_empty_mapping(emitter *yaml_emitter_t) bool {
	panic("stub")
}
func yaml_emitter_check_simple_key(emitter *yaml_emitter_t) bool {
	panic("stub")
}
func yaml_emitter_select_scalar_style(emitter *yaml_emitter_t, event *yaml_event_t) bool {
	panic("stub")
}
func yaml_emitter_process_anchor(emitter *yaml_emitter_t) bool {
	panic("stub")
}
func yaml_emitter_process_tag(emitter *yaml_emitter_t) bool {
	panic("stub")
}
func yaml_emitter_process_scalar(emitter *yaml_emitter_t) bool {
	panic("stub")
}
func yaml_emitter_process_head_comment(emitter *yaml_emitter_t) bool {
	panic("stub")
}
func yaml_emitter_process_line_comment(emitter *yaml_emitter_t) bool {
	panic("stub")
}
func yaml_emitter_process_foot_comment(emitter *yaml_emitter_t) bool {
	panic("stub")
}
func yaml_emitter_analyze_version_directive(emitter *yaml_emitter_t, version_directive *yaml_version_directive_t) bool {
	panic("stub")
}
func yaml_emitter_analyze_tag_directive(emitter *yaml_emitter_t, tag_directive *yaml_tag_directive_t) bool {
	panic("stub")
}
func yaml_emitter_analyze_anchor(emitter *yaml_emitter_t, anchor []byte, alias bool) bool {
	panic("stub")
}
func yaml_emitter_analyze_tag(emitter *yaml_emitter_t, tag []byte) bool {
	panic("stub")
}
func yaml_emitter_analyze_scalar(emitter *yaml_emitter_t, value []byte) bool {
	panic("stub")
}
func yaml_emitter_analyze_event(emitter *yaml_emitter_t, event *yaml_event_t) bool {
	panic("stub")
}
func yaml_emitter_write_bom(emitter *yaml_emitter_t) bool {
	panic("stub")
}
func yaml_emitter_write_indent(emitter *yaml_emitter_t) bool {
	panic("stub")
}
func yaml_emitter_write_indicator(emitter *yaml_emitter_t, indicator []byte, need_whitespace, is_whitespace, is_indention bool) bool {
	panic("stub")
}
func yaml_emitter_write_anchor(emitter *yaml_emitter_t, value []byte) bool {
	panic("stub")
}
func yaml_emitter_write_tag_handle(emitter *yaml_emitter_t, value []byte) bool {
	panic("stub")
}
func yaml_emitter_write_tag_content(emitter *yaml_emitter_t, value []byte, need_whitespace bool) bool {
	panic("stub")
}
func yaml_emitter_write_plain_scalar(emitter *yaml_emitter_t, value []byte, allow_breaks bool) bool {
	panic("stub")
}
func yaml_emitter_write_single_quoted_scalar(emitter *yaml_emitter_t, value []byte, allow_breaks bool) bool {
	panic("stub")
}
func yaml_emitter_write_double_quoted_scalar(emitter *yaml_emitter_t, value []byte, allow_breaks bool) bool {
	panic("stub")
}
func yaml_emitter_write_block_scalar_hints(emitter *yaml_emitter_t, value []byte) bool {
	panic("stub")
}
func yaml_emitter_write_literal_scalar(emitter *yaml_emitter_t, value []byte) bool {
	panic("stub")
}
func yaml_emitter_write_folded_scalar(emitter *yaml_emitter_t, value []byte) bool {
	panic("stub")
}
func yaml_emitter_write_comment(emitter *yaml_emitter_t, comment []byte) bool {
	panic("stub")
}
