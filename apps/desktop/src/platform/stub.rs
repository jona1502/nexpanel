//! Fallback backend for targets without a native implementation yet: every operation is a
//! no-op or reports that it is unsupported.

pub fn hide_from_alt_tab(_: &slint::Window) {}
pub fn position(_: &slint::Window) {}
pub fn alarm() {}
pub fn autostart_value() -> std::io::Result<Option<()>> {
    Ok(None)
}
pub fn restore_autostart(_: Option<()>) -> std::io::Result<()> {
    Ok(())
}
pub fn report_shutdown_error(error: &str) {
    eprintln!("{error}");
}
pub fn read_autostart() -> std::io::Result<bool> {
    Ok(false)
}
pub fn write_autostart(_: bool) -> std::io::Result<()> {
    Err(std::io::Error::other("Autostart benötigt Windows"))
}
pub fn wait_for_process_exit(_: u32, _: std::time::Duration) -> bool {
    true
}
