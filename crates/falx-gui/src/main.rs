//! falx-gui: a viewer for falx documents. It shows the pages of a file
//! and draws them again when the file is saved.

mod app;
mod load;

use std::path::PathBuf;

use clap::Parser;
use eframe::egui;

#[derive(Parser)]
#[command(name = "falx-gui", about = "a viewer for falx documents")]
struct Cli {
    /// The document to show [default: choose one in a dialog]
    #[arg(value_name = "file")]
    file: Option<PathBuf>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("falx")
            .with_app_id("falx-gui")
            .with_inner_size([900.0, 900.0]),
        ..Default::default()
    };
    eframe::run_native(
        "falx-gui",
        options,
        Box::new(move |cc| {
            // egui's own Ctrl+= and Ctrl+- zoom of the whole window
            cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
            Ok(Box::new(app::App::new(cli.file)))
        }),
    )?;
    Ok(())
}
