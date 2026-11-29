//! guff-govet — Rust port of Go vet analysis passes.

mod appends;
mod assign;
mod atomic;
mod bools;
mod buildtag;
mod cgocall;
mod composites;
mod copylocks;
mod deepequalerrors;
mod defers;
mod directive;
mod errorsas;
mod fieldalignment;
mod findcall;
mod expreq;
mod framepointer;
mod govet_util;
mod hostport;
mod httpmux;
mod httpresponse;
mod ifaceassert;
mod inline;
mod lockpath;
mod loopclosure;
mod lostcancel;
mod nilfunc;
mod nilness;
mod printf;
mod reflectvaluecompare;
mod printf_types;
mod printf_wrappers;
mod shadow;
mod shift;
mod sigchanyzer;
mod slog;
mod sortslice;
mod stdmethods;
mod stdversion;
mod stringintconv;
mod structtag;
mod testinggoroutine;
mod testpass;
mod timeformat;
mod unmarshal;
mod unreachable;
mod unsafeptr;
mod unusedresult;
mod unusedwrite;
mod waitgroup;

pub use appends::analyzer as appends_analyzer;
pub use assign::analyzer as assign_analyzer;
pub use atomic::analyzer as atomic_analyzer;
pub use bools::analyzer as bools_analyzer;
pub use buildtag::analyzer as buildtag_analyzer;
pub use cgocall::analyzer as cgocall_analyzer;
pub use composites::analyzer as composites_analyzer;
pub use copylocks::analyzer as copylocks_analyzer;
pub use deepequalerrors::analyzer as deepequalerrors_analyzer;
pub use defers::analyzer as defers_analyzer;
pub use directive::analyzer as directive_analyzer;
pub use errorsas::analyzer as errorsas_analyzer;
pub use findcall::{analyzer as findcall_analyzer, FindcallOptions, FINDCALL_SETTINGS_KEY};
pub use framepointer::analyzer as framepointer_analyzer;
pub use hostport::analyzer as hostport_analyzer;
pub use httpmux::analyzer as httpmux_analyzer;
pub use httpresponse::analyzer as httpresponse_analyzer;
pub use ifaceassert::analyzer as ifaceassert_analyzer;
pub use inline::analyzer as inline_analyzer;
pub use loopclosure::analyzer as loopclosure_analyzer;
pub use lostcancel::analyzer as lostcancel_analyzer;
pub use fieldalignment::analyzer as fieldalignment_analyzer;
pub use nilfunc::analyzer as nilfunc_analyzer;
pub use nilness::analyzer as nilness_analyzer;
pub use printf::analyzer as printf_analyzer;
pub use reflectvaluecompare::analyzer as reflectvaluecompare_analyzer;
pub use shadow::{analyzer as shadow_analyzer, ShadowOptions, SHADOW_SETTINGS_KEY};
pub use shift::analyzer as shift_analyzer;
pub use sigchanyzer::analyzer as sigchanyzer_analyzer;
pub use slog::analyzer as slog_analyzer;
pub use sortslice::analyzer as sortslice_analyzer;
pub use stdmethods::analyzer as stdmethods_analyzer;
pub use stdversion::analyzer as stdversion_analyzer;
pub use stringintconv::analyzer as stringintconv_analyzer;
pub use structtag::analyzer as structtag_analyzer;
pub use testinggoroutine::analyzer as testinggoroutine_analyzer;
pub use testpass::analyzer as tests_analyzer;
pub use timeformat::analyzer as timeformat_analyzer;
pub use unmarshal::analyzer as unmarshal_analyzer;
pub use unreachable::analyzer as unreachable_analyzer;
pub use unsafeptr::analyzer as unsafeptr_analyzer;
pub use unusedresult::analyzer as unusedresult_analyzer;
pub use unusedwrite::analyzer as unusedwrite_analyzer;
pub use waitgroup::analyzer as waitgroup_analyzer;

use guff_analysis::Analyzer;

/// All govet analyzers implemented in this crate.
pub fn analyzers() -> Vec<&'static Analyzer> {
    vec![
        appends::analyzer(),
        assign::analyzer(),
        atomic::analyzer(),
        bools::analyzer(),
        buildtag::analyzer(),
        cgocall::analyzer(),
        composites::analyzer(),
        copylocks::analyzer(),
        deepequalerrors::analyzer(),
        defers::analyzer(),
        directive::analyzer(),
        errorsas::analyzer(),
        findcall::analyzer(),
        framepointer::analyzer(),
        hostport::analyzer(),
        httpmux::analyzer(),
        httpresponse::analyzer(),
        ifaceassert::analyzer(),
        inline::analyzer(),
        loopclosure::analyzer(),
        lostcancel::analyzer(),
        fieldalignment::analyzer(),
        nilfunc::analyzer(),
        nilness::analyzer(),
        printf::analyzer(),
        reflectvaluecompare::analyzer(),
        shadow::analyzer(),
        shift::analyzer(),
        sigchanyzer::analyzer(),
        slog::analyzer(),
        sortslice::analyzer(),
        stdmethods::analyzer(),
        stdversion::analyzer(),
        stringintconv::analyzer(),
        structtag::analyzer(),
        testinggoroutine::analyzer(),
        testpass::analyzer(),
        timeformat::analyzer(),
        unmarshal::analyzer(),
        unreachable::analyzer(),
        unsafeptr::analyzer(),
        unusedresult::analyzer(),
        unusedwrite::analyzer(),
        waitgroup::analyzer(),
    ]
}
