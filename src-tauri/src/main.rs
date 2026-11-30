// Stops Windows from opening a black console window next to the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    lightfolder_lib::run()
}
