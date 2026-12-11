#![windows_subsystem = "windows"]

mod audio;
mod engine;
mod headless;
mod i18n;
mod integrations;
mod presets;
mod ui;

use eframe::egui;
use ui::App;

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut loaded_any = false;

    let load = |fonts: &mut egui::FontDefinitions, key: &str, file: &str| -> bool {
        let path = std::path::Path::new("C:\\Windows\\Fonts").join(file);
        if let Ok(bytes) = std::fs::read(&path) {
            fonts.font_data.insert(
                key.to_owned(),
                std::sync::Arc::new(egui::FontData::from_owned(bytes)),
            );
            true
        } else {
            false
        }
    };

    // Bahnschrift (HTML tasarımındaki --font) + Consolas (mono) varsa birebir hissi verir.
    let sans = load(&mut fonts, "app_sans", "bahnschrift.ttf")
        || load(&mut fonts, "app_sans", "arial.ttf");
    let mono = load(&mut fonts, "app_mono", "consola.ttf")
        || load(&mut fonts, "app_mono", "cour.ttf");

    if sans {
        fonts
            .families
            .entry(egui::FontFamily::Name("app".into()))
            .or_default()
            .insert(0, "app_sans".to_owned());
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(0, "app_sans".to_owned());
        loaded_any = true;
    }
    if mono {
        fonts
            .families
            .entry(egui::FontFamily::Monospace)
            .or_default()
            .insert(0, "app_mono".to_owned());
        loaded_any = true;
    }
    if loaded_any {
        ctx.set_fonts(fonts);
    }
}

fn pid_alive(pid: u32) -> bool {
    #[cfg(windows)]
    unsafe {
        extern "system" {
            fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> *mut std::ffi::c_void;
            fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
        }
        let h = OpenProcess(0x1000, 0, pid);
        if h.is_null() {
            false
        } else {
            CloseHandle(h);
            true
        }
    }
    #[cfg(not(windows))]
    {
        pid != 0
    }
}

fn main() -> eframe::Result<()> {
    // Başsız modlar (CLI / MCP): tek-pencere korumasından önce, GUI açmadan çıkar
    let cli_args: Vec<String> = std::env::args_os()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    if headless::is_headless(&cli_args) {
        std::process::exit(headless::run(&cli_args));
    }

    // Tek pencere: eski kopyaların açık kalıp karışıklık yaratmasını önle
    let lock_path = std::env::temp_dir().join("dialogue-clean.lock");
    let my_pid = std::process::id();
    if let Ok(content) = std::fs::read_to_string(&lock_path) {
        if let Ok(old_pid) = content.trim().parse::<u32>() {
            if old_pid != my_pid && pid_alive(old_pid) {
                return Ok(());
            }
        }
    }
    let _ = std::fs::write(&lock_path, my_pid.to_string());

    let mut style = egui::Style::default();
    style.visuals.dark_mode = true;
    style.visuals.window_fill = egui::Color32::from_rgb(26, 30, 33);
    style.visuals.panel_fill = egui::Color32::from_rgb(24, 28, 31);
    style.visuals.override_text_color = Some(egui::Color32::from_rgb(215, 221, 225));
    style.visuals.widgets.noninteractive.bg_fill = egui::Color32::from_rgb(23, 27, 29);
    style.visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(47, 54, 57));
    style.visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(20, 24, 26);
    style.visuals.widgets.inactive.weak_bg_fill = egui::Color32::from_rgb(22, 26, 28);
    style.visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(58, 66, 70));
    style.visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(28, 33, 36);
    style.visuals.widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(28, 33, 36);
    style.visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(106, 117, 122));
    style.visuals.widgets.active.bg_fill = egui::Color32::from_rgb(32, 38, 40);
    style.visuals.widgets.active.weak_bg_fill = egui::Color32::from_rgb(32, 38, 40);
    style.visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(122, 133, 139));
    style.visuals.selection.bg_fill = egui::Color32::from_rgba_unmultiplied(240, 163, 90, 56);
    style.visuals.selection.stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(240, 163, 90));
    style.visuals.hyperlink_color = egui::Color32::from_rgb(216, 196, 106);
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.menu_width = 340.0;
    style.text_styles.insert(
        egui::TextStyle::Body,
        egui::FontId::new(13.0, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        egui::FontId::new(13.0, egui::FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Small,
        egui::FontId::new(10.0, egui::FontFamily::Proportional),
    );

    let app_icon = egui::IconData {
        rgba: include_bytes!("../assets/icon-256.rgba").to_vec(),
        width: 256,
        height: 256,
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_icon(app_icon)
            .with_title("Dialogue Clean")
            .with_inner_size([1242.0, 735.0])
            .with_min_inner_size([1242.0, 735.0])
            .with_max_inner_size([1242.0, 735.0])
            .with_decorations(false)
            .with_resizable(false),
        ..Default::default()
    };

    eframe::run_native(
        "Dialogue Clean",
        options,
        Box::new(|cc| {
            install_fonts(&cc.egui_ctx);
            cc.egui_ctx.set_style_of(egui::Theme::Dark, style);
            Ok(Box::new(App::new()))
        }),
    )
}
