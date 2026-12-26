// Copyright (c) 2026 the Sarita project authors

//! Calling `sarita_sim_explore` from the tests: strings in and out, the report as JSON.

#![allow(dead_code)]

use sarita_core::ffi::{SaritaCancelToken, SaritaStatus, sarita_string_free};
use sarita_sim::ffi::{SaritaSimExploreProgress, sarita_sim_explore};
use serde_json::Value;
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

pub fn cstr(v: &Value) -> CString {
    CString::new(v.to_string()).expect("C string")
}

/// Takes an owned string from the library.
pub unsafe fn take(ptr: *mut c_char) -> String {
    assert!(!ptr.is_null());
    // SAFETY: a NUL-terminated string returned by the library, freed once below.
    let s = unsafe { CStr::from_ptr(ptr) }
        .to_str()
        .expect("UTF-8")
        .to_string();
    // SAFETY: returned by the library, not freed before.
    unsafe { sarita_string_free(ptr) };
    s
}

/// Explores through `sarita_sim_explore`; the report as JSON.
pub fn explore(
    scenario: &Value,
    options: &Value,
    cancel: *mut SaritaCancelToken,
    progress: *mut SaritaSimExploreProgress,
) -> Value {
    let (scenario, options) = (cstr(scenario), cstr(options));
    let mut out = std::ptr::null_mut();
    // SAFETY: NUL-terminated documents, handles null or live for the call, writable out.
    let status = unsafe {
        sarita_sim_explore(
            scenario.as_ptr(),
            options.as_ptr(),
            cancel,
            progress,
            &raw mut out,
        )
    };
    assert_eq!(status, SaritaStatus::Ok);
    // SAFETY: the report just returned.
    serde_json::from_str(&unsafe { take(out) }).expect("report JSON")
}
