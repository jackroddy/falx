//! falx-gui: a viewer for falx documents. It shows the pages of each
//! file in a tab and draws them again when the file is saved, or shows
//! the source an editor sends over stdin or a socket.

mod app;
mod config;
mod document;
mod geometry;
mod link;
mod load;
mod loader;
mod neovim;
mod pages;
mod rasters;
mod tabs;
mod timing;
mod wake;

#[cfg(test)]
mod simulate;

use std::path::PathBuf;
use std::sync::Arc;

use clap::Parser;

#[derive(Parser)]
#[command(name = "falx-gui", about = "a viewer for falx documents")]
struct Cli {
    /// Show the source an editor sends as JSON lines on stdin, and answer on stdout
    #[arg(long, conflicts_with = "files")]
    stdio: bool,

    /// The documents to show, one tab each, with the last in front
    /// [default: choose one in a dialog]
    #[arg(value_name = "file")]
    files: Vec<PathBuf>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let mut window = una::App::new("falx-gui")?;
    window.set_title("falx");
    let waker = window.waker();
    let wake: wake::Wake = Arc::new(move || waker.wake());
    let socket = link::socket_path(
        std::env::var_os("XDG_RUNTIME_DIR").as_deref(),
        std::env::var_os("USER").as_deref(),
        std::process::id(),
    );
    let mut app = app::App::new(wake, cli.files, cli.stdio, socket, config::settings());
    window.run(|ui| app.frame(ui));
    Ok(())
}
