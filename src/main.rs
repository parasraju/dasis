#![windows_subsystem = "windows"]

mod desktop;
mod share;

fn main() {
    if let Err(error) = desktop::run() {
        native_windows_gui::simple_message("Dasis could not open", &error.to_string());
    }
}
