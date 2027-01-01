//! Automexia application platform.
//!
//! Rio remains the terminal engine in the 0.x line, but Automexia-owned
//! features live behind this boundary so they do not spread through VT/PTY,
//! renderer backends, or platform-specific windowing code.

pub mod api;
pub mod browser_search;
pub mod builtins;
pub(crate) mod cli_process;
pub(crate) mod command_preferences;
#[cfg(not(target_arch = "wasm32"))]
pub mod config_check;
#[cfg(not(target_arch = "wasm32"))]
pub mod connections;
#[cfg(not(target_arch = "wasm32"))]
pub mod default_terminal;
pub mod desktop_open;
mod desktop_path;
pub mod directory_open;
#[cfg(not(target_arch = "wasm32"))]
pub mod ecosystem;
pub mod editor;
#[cfg(not(target_arch = "wasm32"))]
pub mod elevation;
#[doc(hidden)]
pub mod export;
#[cfg(not(target_arch = "wasm32"))]
pub mod extension_host;
#[cfg(not(target_arch = "wasm32"))]
pub mod file_link;
#[cfg(not(target_arch = "wasm32"))]
pub mod font_preferences;
#[cfg(not(target_arch = "wasm32"))]
pub mod general_preferences;
pub mod ghostty_migration;
mod git_changes;
pub mod google;
#[doc(hidden)]
pub mod inline_tables;
pub(crate) mod installed_shells;
#[cfg(not(target_arch = "wasm32"))]
pub mod interface_preferences;
mod kubernetes_probe;
#[doc(hidden)]
pub mod local_tools;
pub mod marketplace;
pub mod migration;
#[doc(hidden)]
pub mod output_semantics;
#[cfg(not(target_arch = "wasm32"))]
pub mod package_customizations;
#[cfg(not(target_arch = "wasm32"))]
pub mod paste_image;
pub mod places;
#[cfg(windows)]
pub(crate) mod powershell_policy;
#[cfg(not(target_arch = "wasm32"))]
pub mod preferences;
#[doc(hidden)]
pub mod presentation;
pub(crate) mod private_fs;
pub mod problem_report;
pub mod profiles;
#[cfg(target_os = "windows")]
#[doc(hidden)]
pub mod prompt_discovery;
pub mod quick_actions;
pub mod repository_open;
pub mod runtime;
#[doc(hidden)]
pub mod semantic_surfaces;
pub mod session_recovery;
pub mod settings_extensions;
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub mod shell;
pub mod shell_integration;
#[doc(hidden)]
pub mod shortcut_preferences;
pub mod ssh_cache;
#[doc(hidden)]
pub mod ssh_helper;
pub mod ssh_integration;
pub(crate) mod ssh_scope;
pub(crate) mod ssh_terminal;
pub(crate) mod ssh_terminfo;
pub(crate) mod ssh_terminfo_cache;
pub(crate) mod ssh_upload;
pub mod ssh_wrapper;
mod state;
pub mod suggestions;
pub mod table_output;
pub mod theme;
pub mod theme_gallery;
pub mod theme_gallery_io;
pub mod ui;
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub mod update_background;
#[cfg(not(target_arch = "wasm32"))]
pub mod update_check;
#[cfg(not(target_arch = "wasm32"))]
mod update_install;
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub mod update_staging;
#[cfg(feature = "visual-test-hooks")]
pub mod visual_test_hooks;
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub mod whats_new;
#[cfg(windows)]
pub(crate) mod windows_pipe_security;
#[cfg(any(windows, test))]
#[doc(hidden)]
pub mod wsl;
/// WSL resource profiles build on every platform, so that their rules are
/// tested everywhere; only reading WSL is Windows code.
#[doc(hidden)]
pub mod wsl_resources;
