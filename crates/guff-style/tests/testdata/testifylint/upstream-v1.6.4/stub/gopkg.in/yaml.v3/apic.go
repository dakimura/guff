package yaml

import (
	"io"
)

func yaml_insert_token(parser *yaml_parser_t, pos int, token *yaml_token_t) {
	panic("stub")
}
func yaml_parser_initialize(parser *yaml_parser_t) bool {
	panic("stub")
}
func yaml_parser_delete(parser *yaml_parser_t) {
	panic("stub")
}
func yaml_string_read_handler(parser *yaml_parser_t, buffer []byte) (n int, err error) {
	panic("stub")
}
func yaml_reader_read_handler(parser *yaml_parser_t, buffer []byte) (n int, err error) {
	panic("stub")
}
func yaml_parser_set_input_string(parser *yaml_parser_t, input []byte) {
	panic("stub")
}
func yaml_parser_set_input_reader(parser *yaml_parser_t, r io.Reader) {
	panic("stub")
}
func yaml_parser_set_encoding(parser *yaml_parser_t, encoding yaml_encoding_t) {
	panic("stub")
}
func yaml_emitter_initialize(emitter *yaml_emitter_t) {
	panic("stub")
}
func yaml_emitter_delete(emitter *yaml_emitter_t) {
	panic("stub")
}
func yaml_string_write_handler(emitter *yaml_emitter_t, buffer []byte) error {
	panic("stub")
}
func yaml_writer_write_handler(emitter *yaml_emitter_t, buffer []byte) error {
	panic("stub")
}
func yaml_emitter_set_output_string(emitter *yaml_emitter_t, output_buffer *[]byte) {
	panic("stub")
}
func yaml_emitter_set_output_writer(emitter *yaml_emitter_t, w io.Writer) {
	panic("stub")
}
func yaml_emitter_set_encoding(emitter *yaml_emitter_t, encoding yaml_encoding_t) {
	panic("stub")
}
func yaml_emitter_set_canonical(emitter *yaml_emitter_t, canonical bool) {
	panic("stub")
}
func yaml_emitter_set_indent(emitter *yaml_emitter_t, indent int) {
	panic("stub")
}
func yaml_emitter_set_width(emitter *yaml_emitter_t, width int) {
	panic("stub")
}
func yaml_emitter_set_unicode(emitter *yaml_emitter_t, unicode bool) {
	panic("stub")
}
func yaml_emitter_set_break(emitter *yaml_emitter_t, line_break yaml_break_t) {
	panic("stub")
}
func yaml_stream_start_event_initialize(event *yaml_event_t, encoding yaml_encoding_t) {
	panic("stub")
}
func yaml_stream_end_event_initialize(event *yaml_event_t) {
	panic("stub")
}
func yaml_document_start_event_initialize(event *yaml_event_t, version_directive *yaml_version_directive_t, tag_directives []yaml_tag_directive_t, implicit bool) {
	panic("stub")
}
func yaml_document_end_event_initialize(event *yaml_event_t, implicit bool) {
	panic("stub")
}
func yaml_alias_event_initialize(event *yaml_event_t, anchor []byte) bool {
	panic("stub")
}
func yaml_scalar_event_initialize(event *yaml_event_t, anchor, tag, value []byte, plain_implicit, quoted_implicit bool, style yaml_scalar_style_t) bool {
	panic("stub")
}
func yaml_sequence_start_event_initialize(event *yaml_event_t, anchor, tag []byte, implicit bool, style yaml_sequence_style_t) bool {
	panic("stub")
}
func yaml_sequence_end_event_initialize(event *yaml_event_t) bool {
	panic("stub")
}
func yaml_mapping_start_event_initialize(event *yaml_event_t, anchor, tag []byte, implicit bool, style yaml_mapping_style_t) {
	panic("stub")
}
func yaml_mapping_end_event_initialize(event *yaml_event_t) {
	panic("stub")
}
func yaml_event_delete(event *yaml_event_t) {
	panic("stub")
}
