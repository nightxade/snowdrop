//! Snowdrop's desktop shell without a window: encrypted storage, the vault, the
//! signal-cli process, logs and notifications. The window drives it through
//! [`service::Service`], [`storage::StorageService`] and [`control`].
//! See docs/agents/DESKTOP.md and docs/agents/ENCRYPTION.md.

// Several types hold keys or plaintext; not having `Debug` keeps them out of logs.
#![allow(missing_debug_implementations)]
// Style lints only, on code carried over unchanged from the Tauri shell, whose
// tests have to keep passing as they are.
#![allow(
    clippy::assigning_clones,
    clippy::case_sensitive_file_extension_comparisons,
    clippy::doc_markdown,
    clippy::format_collect,
    clippy::format_push_string,
    clippy::ignore_without_reason,
    clippy::ignored_unit_patterns,
    clippy::items_after_statements,
    clippy::large_stack_arrays,
    clippy::manual_is_multiple_of,
    clippy::manual_let_else,
    clippy::map_unwrap_or,
    clippy::match_same_arms,
    clippy::needless_pass_by_value,
    clippy::needless_raw_string_hashes,
    clippy::redundant_closure_for_method_calls,
    clippy::return_self_not_must_use,
    clippy::semicolon_if_nothing_returned,
    clippy::similar_names,
    clippy::single_match_else,
    clippy::struct_excessive_bools,
    clippy::struct_field_names,
    clippy::too_many_lines,
    clippy::trivially_copy_pass_by_ref,
    clippy::unnecessary_wraps,
    clippy::unnested_or_patterns,
    clippy::unused_async,
    clippy::unused_self,
    clippy::used_underscore_binding,
    clippy::borrow_as_ptr,
    clippy::wildcard_imports
)]
// Helpers beside the tests, where a failed step should end the test.
#![cfg_attr(test, allow(clippy::unwrap_used))]

pub use snowdrop_crypto as aead;

pub mod app_id;
pub mod applog;
pub mod attachment_scratch;
pub mod cancel;
pub mod config;
pub mod configdir;
pub mod control;
pub mod core_dumps;
pub mod daemon_switch;
pub mod error;
pub mod event_journal;
pub mod events;
pub mod export_crypto;
pub mod external;
pub mod jsonrpc;
pub mod keyslots;
pub mod link_preview;
pub mod logfile;
pub mod native_build;
pub mod notifications;
pub mod old_app;
pub mod open_link;
pub mod perf;
pub mod process;
pub mod redact;
pub mod rpc_guard;
pub mod secrets;
pub mod service;
pub mod signal_cli_install;
pub mod startup;
pub mod storage;
pub mod vault;
pub mod vault_bridge;
