// On Windows, don't open a console window alongside the app.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod editor;
mod explorer;
mod fonts;
mod glass;
mod highlight;
mod lexer;
mod logo;
mod motion;
mod overlays;
mod runner;
mod settings;
mod text_ops;
mod theme;
mod widgets;

fn main() -> eframe::Result<()> {
    // `pyforge script.py` or `pyforge some/folder`
    let open = std::env::args_os().nth(1).map(|a| {
        let p = std::path::PathBuf::from(a);
        std::fs::canonicalize(&p).unwrap_or(p)
    });

    // The icon is compiled into the binary so the app stays a single file.
    let icon = std::sync::Arc::new(
        eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon-256.png"))
            .expect("the bundled icon is a valid PNG"),
    );
    let logo = icon.clone();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(app::APP_NAME)
            .with_app_id("pyforge")
            .with_icon(icon)
            .with_inner_size([1180.0, 760.0 + widgets::TITLE_H])
            .with_min_inner_size([640.0, 420.0 + widgets::TITLE_H])
            // The next three only do anything on macOS. They make the system's
            // title bar see-through and drop its text, so the app can draw the
            // icon and the title there itself. The window buttons stay.
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false),
        ..Default::default()
    };
    eframe::run_native(
        app::APP_NAME,
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, open, &logo)))),
    )
}
