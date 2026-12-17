//! Service Builder desktop app (egui).

fn main() -> std::process::ExitCode {
    // `service-builder describe`, `service-builder patch ...`: the `sb` commands, for an agent or a script. No window.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args
        .first()
        .is_some_and(|word| sb_app::cli::is_command(word))
    {
        return sb_app::cli::run(&args);
    }
    // `service-builder <project>` opens that project at start.
    let open = match args.as_slice() {
        [path] => Some(std::path::PathBuf::from(path)),
        _ => None,
    };
    let icon =
        eframe::icon_data::from_png_bytes(include_bytes!("../data/service-builder.png")).ok();
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title(sb_egui::app::TITLE)
        .with_app_id("dev.servicebuilder.app")
        .with_inner_size([1480.0, 920.0])
        .with_min_inner_size([960.0, 600.0]);
    if let Some(icon) = icon {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    match eframe::run_native(
        sb_egui::app::TITLE,
        options,
        Box::new(move |cc| Ok(Box::new(sb_egui::App::new(cc, open)))),
    ) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::ExitCode::from(1)
        }
    }
}
