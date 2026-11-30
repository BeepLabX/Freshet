// Freshet 2.0: winget app updates with verification and history.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod backend;
mod icons;
mod platform;
mod preview;
mod running;
mod selfupdate;

use std::sync::Arc;
use std::time::Duration;

use freshet_core::storage::{self, Storage};
use slint::ComponentHandle;

slint::include_modules!();

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn fail(text: &str) -> ! {
    platform::alert(&format!("Freshet을 시작하지 못했습니다.\n\n{text}"));
    std::process::exit(1);
}

fn apply_look(ui: &AppWindow, theme_arg: Option<&str>) -> bool {
    let theme = ui.global::<Theme>();
    let look = platform::system_look();
    theme.set_dark(match theme_arg {
        Some("dark") => true,
        Some("light") => false,
        _ => look.dark,
    });
    if let Some(hc) = look.high_contrast {
        theme.set_high_contrast(true);
        theme.set_hc_window(hc.window);
        theme.set_hc_control(hc.control);
        theme.set_hc_window_text(hc.window_text);
        theme.set_hc_gray_text(hc.gray_text);
        theme.set_hc_highlight(hc.highlight);
        theme.set_hc_hot_track(hc.hot_track);
        theme.set_hc_highlight_text(hc.highlight_text);
    }
    look.reduce_motion
}

fn main() {
    selfupdate::startup();
    // Shortcuts start Freshet inside its install folder; leave it, so nothing
    // started from here keeps that folder from being replaced or removed.
    let _ = std::env::set_current_dir(freshet_core::process::neutral_dir());
    let args: Vec<String> = std::env::args().collect();
    // The elevated copy that updates one package for a "run as administrator"
    // attempt: no window, no settings, only that one checked winget command.
    if args.get(1).is_some_and(|a| a == freshet_core::process::elevated::SWITCH) {
        std::process::exit(freshet_core::process::elevated::main(&args[2..]));
    }
    // `--preview` shows the real window over sample data in a throwaway folder;
    // it never runs winget.
    let preview = args.iter().any(|a| a == "--preview");
    #[cfg(feature = "verify")]
    if args.iter().any(|a| a == "--update-test") {
        std::process::exit(update_test());
    }
    #[cfg(all(feature = "verify", feature = "net"))]
    if let Some(key) = arg_value(&args, "--feed-check") {
        std::process::exit(selfupdate::feed_check(args.iter().any(|a| a == "--prerelease"), &key));
    }

    let _instance = if preview {
        None
    } else {
        match platform::single_instance() {
            Some(i) => Some(i),
            None => {
                platform::alert("Freshet이 이미 실행 중입니다. 작업 표시줄에서 기존 창을 확인하세요.");
                return;
            }
        }
    };

    let root = if preview { std::env::temp_dir().join(format!("freshet-preview-{}", std::process::id())) } else { storage::default_root() };
    let storage = Storage::open(&root).unwrap_or_else(|e| fail(&e.to_string()));
    let mut prefs = storage.read_preferences().unwrap_or_else(|e| fail(&e.to_string()));
    let backend: Arc<dyn backend::Backend> = if preview {
        let rows = arg_value(&args, "--rows").and_then(|v| v.parse().ok()).unwrap_or(24);
        let sample = preview::Preview::new(rows);
        sample.seed(&storage, &mut prefs);
        Arc::new(sample)
    } else {
        Arc::new(backend::Real::new(root.clone()))
    };

    let ui = AppWindow::new().unwrap_or_else(|e| fail(&e.to_string()));
    let theme = arg_value(&args, "--theme");
    let system_reduce_motion = apply_look(&ui, theme.as_deref());
    if let Some(page) = arg_value(&args, "--page").and_then(|v| v.parse().ok()) {
        ui.set_page(page);
    }
    app::App::install(&ui, storage, prefs, backend, app::Options { preview, system_reduce_motion, theme });

    let commands = ui.as_weak();
    ui.global::<Caption>().on_command(move |kind| {
        if let Some(ui) = commands.upgrade() {
            platform::caption_command(ui.window(), kind);
        }
    });

    ui.show().unwrap_or_else(|e| fail(&e.to_string()));
    let weak = ui.as_weak();
    slint::Timer::single_shot(Duration::ZERO, move || {
        if let Some(ui) = weak.upgrade() {
            let t = ui.global::<Theme>();
            platform::style_title_bar(ui.window(), t.get_bg(), t.get_text(), t.get_dark());
            let caption = ui.as_weak();
            let custom = platform::custom_caption(ui.window(), move |state| {
                if let Some(ui) = caption.upgrade() {
                    let c = ui.global::<Caption>();
                    c.set_hover(state.hover);
                    c.set_pressed(state.pressed);
                    c.set_active(state.active);
                    c.set_maximized(state.maximized);
                }
            });
            ui.global::<Caption>().set_enabled(custom);
            freshet_core::process::elevated::OWNER_WINDOW.store(platform::window_handle(ui.window()), std::sync::atomic::Ordering::Relaxed);
        }
        app::App::started();
    });

    #[cfg(feature = "verify")]
    if let Some(path) = arg_value(&args, "--snapshot") {
        snapshot_when_idle(ui.as_weak(), path, arg_value(&args, "--drive"), std::time::Instant::now());
    }

    if let Err(e) = slint::run_event_loop() {
        fail(&e.to_string());
    }
    if preview {
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// Waits for the scan and metadata to settle, optionally presses through one
/// flow (`--drive`) and waits again, then writes a PNG and quits.
#[cfg(feature = "verify")]
fn snapshot_when_idle(weak: slint::Weak<AppWindow>, path: String, drive: Option<String>, since: std::time::Instant) {
    slint::Timer::single_shot(Duration::from_millis(200), move || {
        let settled = since.elapsed() > Duration::from_millis(800) && app::App::is_idle();
        if !settled && since.elapsed() < Duration::from_secs(60) {
            return snapshot_when_idle(weak, path, drive, since);
        }
        if let Some(step) = drive {
            app::App::drive(&step);
            return snapshot_when_idle(weak, path, None, std::time::Instant::now());
        }
        if let Some(ui) = weak.upgrade()
            && let Err(e) = snapshot(&ui, &path)
        {
            eprintln!("snapshot failed: {e}");
            std::process::exit(2);
        }
        let _ = slint::quit_event_loop();
    });
}

#[cfg(feature = "verify")]
fn snapshot(ui: &AppWindow, path: &str) -> Result<(), Box<dyn std::error::Error>> {
    let buf = ui.window().take_snapshot()?;
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut enc = png::Encoder::new(file, buf.width(), buf.height());
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(buf.as_bytes())?;
    Ok(())
}

/// CI check of the self-update path on a throwaway install: no window, prints
/// each step and applies the update the feed offers.
#[cfg(feature = "verify")]
fn update_test() -> i32 {
    let prerelease = std::env::var("FRESHET_UPDATE_PRERELEASE").is_ok_and(|v| v == "1");
    let Some(updater) = selfupdate::Updater::new(Arc::new(std::sync::atomic::AtomicBool::new(prerelease))) else {
        println!("update-test: not installed or no release key");
        return 3;
    };
    println!("update-test: current {}", updater.current());
    let info = match updater.check() {
        Ok(Some(info)) => info,
        Ok(None) => {
            println!("update-test: no update");
            return 4;
        }
        Err(e) => {
            println!("update-test: check failed: {e}");
            return 5;
        }
    };
    println!("update-test: offer {}", selfupdate::version(&info));
    let (tx, _rx) = std::sync::mpsc::channel();
    if let Err(e) = updater.download(&info, tx) {
        println!("update-test: download failed: {e}");
        return 6;
    }
    match updater.apply_after_exit(&info) {
        Ok(()) => {
            println!("update-test: applying after exit");
            0
        }
        Err(e) => {
            println!("update-test: apply failed: {e}");
            7
        }
    }
}
