//! Revive rule implementations (golint-default subset).

mod add_constant;
mod argument_limit;
mod atomic;
mod blank_imports;
mod bare_return;
mod banned_characters;
mod bool_literal_in_expr;
mod call_to_gc;
mod cognitive_complexity;
mod comment_spacings;
mod comments_density;
mod confusing_naming;
mod confusing_results;
mod constant_logical_expr;
mod context_as_argument;
mod context_keys_type;
mod cyclomatic;
mod datarace;
mod defer;
mod deep_exit;
mod dot_imports;
mod duplicated_imports;
mod early_return;
mod empty_block;
mod empty_lines;
mod enforce_map_style;
mod enforce_repeated_arg_type_style;
mod enforce_slice_style;
mod enforce_switch_style;
mod epoch_naming;
mod error_naming;
mod error_return;
mod error_strings;
mod errorf;
mod exported;
mod file_header;
mod file_length_limit;
mod max_public_structs;
mod filename_format;
mod flag_parameter;
mod forbidden_call_in_wg_go;
mod function_length;
mod function_result_limit;
mod get_return;
mod identical_branches;
mod identical_ifelseif_branches;
mod identical_ifelseif_conditions;
mod identical_switch_branches;
mod identical_switch_conditions;
mod if_return;
mod import_alias_naming;
mod import_shadowing;
mod imports_blocklist;
mod increment_decrement;
mod inefficient_map_lookup;
mod indent_error_flow;
mod line_length_limit;
mod max_control_nesting;
mod modifies_parameter;
mod modifies_value_receiver;
mod marshal_receiver;
mod multiline_if_init;
mod nested_structs;
mod optimize_operands_order;
mod package_comments;
mod package_directory_mismatch;
mod package_naming;
mod range;
mod range_val_address;
mod range_val_in_closure;
mod redundant_import_alias;
mod receiver_naming;
mod redefines_builtin_id;
mod string_of_int;
mod redundant_test_main_exit;
mod string_format;
mod struct_tag;
mod superfluous_else;
mod time_date;
mod time_equal;
mod time_naming;
mod unchecked_type_assertion;
mod unconditional_recursion;
mod unexported_naming;
mod unexported_return;
mod unhandled_error;
mod unnecessary_format;
mod unnecessary_if;
mod unnecessary_stmt;
mod unsecure_url_scheme;
mod unreachable_code;
mod use_slices_sort;
mod useless_break;
mod useless_fallthrough;
mod unused_parameter;
mod unused_receiver;
mod use_any;
mod use_errors_new;
mod use_slices_concat;
mod use_waitgroup_go;
mod redundant_build_tag;
mod use_fmt_print;
mod var_declaration;
mod var_naming;
mod waitgroup_by_value;
mod shared_walk;

use guff_analysis::Pass;

pub(crate) use defer::allow_from_arg_list as defer_allow_from_arg_list;

use crate::config;
use crate::failure::Failure;
use crate::ifelse;

/// Run one of [`crate::revive_types::TYPED_RULES`] on its own.
pub fn apply_typed_rule(name: &str, pass: &Pass<'_>) -> Vec<Failure> {
    match name {
        "context-keys-type" => context_keys_type::apply(pass),
        "epoch-naming" => epoch_naming::apply(pass),
        "inefficient-map-lookup" => inefficient_map_lookup::apply(pass),
        "string-of-int" => string_of_int::apply(pass),
        "time-equal" => time_equal::apply(pass),
        "time-naming" => time_naming::apply(pass),
        "unhandled-error" => unhandled_error::apply(pass),
        "var-declaration" => var_declaration::apply(pass),
        _ => unreachable!("{name} is not a typed rule"),
    }
}

pub fn run_enabled_rules(pass: &Pass<'_>) -> Vec<Failure> {
    let settings = config::effective_settings(pass);
    let all = config::all_rules();
    let mut shared = shared_walk::run_shared(pass);
    let mut ifelse_failures = ifelse::run_enabled(pass);
    let mut out = Vec::new();
    let mut run = |name: &str, f: fn(&Pass<'_>) -> Vec<Failure>| {
        if settings.rule_enabled(name, config::DEFAULT_RULES, all) {
            if let Some(failures) = shared.remove(name) {
                out.extend(failures);
            } else if let Some(failures) = ifelse_failures.remove(name) {
                out.extend(failures);
            } else {
                out.extend(f(pass));
            }
        }
    };
    run("blank-imports", blank_imports::apply);
    run("context-as-argument", context_as_argument::apply);
    run("context-keys-type", context_keys_type::apply);
    run("dot-imports", dot_imports::apply);
    run("empty-block", empty_block::apply);
    run("error-naming", error_naming::apply);
    run("error-return", error_return::apply);
    run("error-strings", error_strings::apply);
    run("errorf", errorf::apply);
    run("exported", exported::apply);
    run("increment-decrement", increment_decrement::apply);
    run("indent-error-flow", indent_error_flow::apply);
    run("package-comments", package_comments::apply);
    run("range", range::apply);
    run("receiver-naming", receiver_naming::apply);
    run("redefines-builtin-id", redefines_builtin_id::apply);
    run("superfluous-else", superfluous_else::apply);
    run("time-naming", time_naming::apply);
    run("unexported-return", unexported_return::apply);
    run("unreachable-code", unreachable_code::apply);
    run("unused-parameter", unused_parameter::apply);
    run("var-declaration", var_declaration::apply);
    run("var-naming", var_naming::apply);
    run("atomic", atomic::apply);
    run("bare-return", bare_return::apply);
    run("bool-literal-in-expr", bool_literal_in_expr::apply);
    run("call-to-gc", call_to_gc::apply);
    run("cyclomatic", cyclomatic::apply);
    run("duplicated-imports", duplicated_imports::apply);
    run("if-return", if_return::apply);
    run("string-of-int", string_of_int::apply);
    run("time-equal", time_equal::apply);
    run("unchecked-type-assertion", unchecked_type_assertion::apply);
    run("unconditional-recursion", unconditional_recursion::apply);
    run("unnecessary-format", unnecessary_format::apply);
    run("use-errors-new", use_errors_new::apply);
    run("waitgroup-by-value", waitgroup_by_value::apply);
    run("cognitive-complexity", cognitive_complexity::apply);
    run("constant-logical-expr", constant_logical_expr::apply);
    run("import-shadowing", import_shadowing::apply);
    run("struct-tag", struct_tag::apply);
    run("time-date", time_date::apply);
    run("unhandled-error", unhandled_error::apply);
    run("unnecessary-stmt", unnecessary_stmt::apply);
    run("add-constant", add_constant::apply);
    run("argument-limit", argument_limit::apply);
    run("early-return", early_return::apply);
    run("deep-exit", deep_exit::apply);
    run("get-return", get_return::apply);
    run("redundant-import-alias", redundant_import_alias::apply);
    run("unnecessary-if", unnecessary_if::apply);
    run("defer", defer::apply);
    run("flag-parameter", flag_parameter::apply);
    run("function-length", function_length::apply);
    run("function-result-limit", function_result_limit::apply);
    run("use-any", use_any::apply);
    run("use-fmt-print", use_fmt_print::apply);
    run("unused-receiver", unused_receiver::apply);
    run("modifies-parameter", modifies_parameter::apply);
    run("identical-branches", identical_branches::apply);
    run("identical-ifelseif-branches", identical_ifelseif_branches::apply);
    run("identical-ifelseif-conditions", identical_ifelseif_conditions::apply);
    run("identical-switch-branches", identical_switch_branches::apply);
    run("identical-switch-conditions", identical_switch_conditions::apply);
    run("line-length-limit", line_length_limit::apply);
    run("max-control-nesting", max_control_nesting::apply);
    run("nested-structs", nested_structs::apply);
    run("unexported-naming", unexported_naming::apply);
    run("empty-lines", empty_lines::apply);
    run("optimize-operands-order", optimize_operands_order::apply);
    run("range-val-in-closure", range_val_in_closure::apply);
    run("confusing-results", confusing_results::apply);
    run("confusing-naming", confusing_naming::apply);
    run("imports-blocklist", imports_blocklist::apply);
    run("string-format", string_format::apply);
    run("file-header", file_header::apply);
    run("import-alias-naming", import_alias_naming::apply);
    run("useless-break", useless_break::apply);
    run("useless-fallthrough", useless_fallthrough::apply);
    run("modifies-value-receiver", modifies_value_receiver::apply);
    run("range-val-address", range_val_address::apply);
    run("unsecure-url-scheme", unsecure_url_scheme::apply);
    run("banned-characters", banned_characters::apply);
    run("file-length-limit", file_length_limit::apply);
    run("max-public-structs", max_public_structs::apply);
    run("filename-format", filename_format::apply);
    run("multiline-if-init", multiline_if_init::apply);
    run("marshal-receiver", marshal_receiver::apply);
    run("use-slices-concat", use_slices_concat::apply);
    run("use-waitgroup-go", use_waitgroup_go::apply);
    run("redundant-build-tag", redundant_build_tag::apply);
    run("package-naming", package_naming::apply);
    run("use-slices-sort", use_slices_sort::apply);
    run("inefficient-map-lookup", inefficient_map_lookup::apply);
    run("redundant-test-main-exit", redundant_test_main_exit::apply);
    run("comment-spacings", comment_spacings::apply);
    run("epoch-naming", epoch_naming::apply);
    run("comments-density", comments_density::apply);
    run("datarace", datarace::apply);
    run("enforce-map-style", enforce_map_style::apply);
    run("enforce-slice-style", enforce_slice_style::apply);
    run("enforce-switch-style", enforce_switch_style::apply);
    run("enforce-repeated-arg-type-style", enforce_repeated_arg_type_style::apply);
    run("package-directory-mismatch", package_directory_mismatch::apply);
    run("forbidden-call-in-wg-go", forbidden_call_in_wg_go::apply);
    out
}
