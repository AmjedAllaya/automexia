// Fork of wezterm-char-props (MIT, Wez Furlong).
// Upstream: https://github.com/wezterm/wezterm/tree/main/wezterm-char-props
//
// Reduced to the two data tables Rio needs for handling Unicode emoji
// variation selectors (VS15 / VS16) at the terminal grid level:
//   - `emoji_presentation`: Emoji_Presentation=Yes set
//   - `emoji_variation`:    entries of emoji-variation-sequences.txt
// Both are generated; the header of each file names the Unicode version.
//
// `Presentation` in `emoji` is the thin wrapper around those two tables
// that `rio-backend`'s `input()` path uses to decide whether a VS15 / VS16
// should promote or narrow the preceding cell's width.
//
// Nerd Fonts are intentionally NOT handled here — Rio sizes those at
// render time via `pua_constraint_width` in the rioterm renderer rather
// than promoting their grid cells, which avoids the wcwidth disagreement
// problem that VS16 has for emoji.
//
// To refresh the tables for a newer Unicode revision, run
// `python3 tools/ci/refresh_emoji_tables.py <UCD directory>` (it needs
// `ucd-generate` 0.3.1 and `rustfmt` on PATH and downloads nothing), then
// update the pinned entry count in `emoji.rs`. Keep emoji_variation entries in
// phf_map! so the compile-time generator and lookup runtime always use matching
// hash layouts.

#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]

pub mod emoji;
pub mod emoji_presentation;
pub mod emoji_variation;
