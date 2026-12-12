// On Windows, don't open a console window alongside the app.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod book;
mod conf;
mod editor;
mod explorer;
mod files;
mod fonts;
mod glass;
mod grammar;
mod grid;
mod highlight;
mod install;
mod kind;
mod lang;
mod lexer;
mod logo;
mod motion;
mod office;
mod open_files;
mod outside;
mod overlays;
mod pictures;
mod reader;
mod run;
mod runner;
mod settings;
mod table;
mod text_ops;
mod theme;
mod tone;
mod widgets;

fn main() -> eframe::Result<()> {
    // Started by a Stoke window to read a workbook for it: do that, write the
    // answer and end. No window is made. See `src/book.rs`.
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|flag| flag == book::HELPER_FLAG) {
        use std::io::Write;
        let file = args.next().map(std::path::PathBuf::from);
        let (code, out, why) = book::answer(file.as_deref());
        let _ = std::io::stdout().write_all(&out);
        if !why.is_empty() {
            eprintln!("{why}");
        }
        std::process::exit(code);
    }

    // `stoke script.py` or `stoke some/folder`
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
            .with_app_id("stoke")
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
    // Stoke makes the event loop itself, rather than through
    // `eframe::run_native`, so that it can start listening for files the
    // system asks it to open before the loop runs. A file opened from the
    // Finder while Stoke is not yet running is asked for during start-up.
    let event_loop = winit::event_loop::EventLoop::<eframe::UserEvent>::with_user_event()
        .build()
        .map_err(|e| eframe::Error::AppCreation(Box::new(e)))?;
    open_files::listen();
    let mut app = eframe::create_native(
        app::APP_NAME,
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, open, &logo)))),
        &event_loop,
    );
    event_loop
        .run_app(&mut app)
        .map_err(|e| eframe::Error::AppCreation(Box::new(e)))
}
