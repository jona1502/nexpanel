pub mod accent;
pub mod clock;
pub mod config;
pub mod hotkey;
pub mod hotkey_sync;
pub mod logging;
pub mod meter;
pub mod nexsearch;
// Pure logic is shared; its only callers are the Windows backends until the Linux ones land.
#[cfg_attr(not(windows), allow(dead_code))]
pub mod platform;
pub mod popup_state;
pub mod search_window;
pub mod services;
pub mod settings_worker;
pub mod time_input;
pub mod time_tools;
// Pure logic is shared; its only callers are the Windows backends until the Linux ones land.
#[cfg_attr(not(windows), allow(dead_code))]
pub mod tray;
pub mod ui_models;
pub mod update;
