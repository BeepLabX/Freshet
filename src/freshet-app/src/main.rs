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

#[derive(Debug, PartialEq, Eq)]
enum StartupMode {
    ElevatedBatch,
    LegacyElevatedUpgrade,
    Normal,
}

fn startup_mode(args: &[String]) -> StartupMode {
    match args.get(1).map(String::as_str) {
        Some(a) if a == freshet_core::elevation::SWITCH => StartupMode::ElevatedBatch,
        Some("--elevated-upgrade") => StartupMode::LegacyElevatedUpgrade,
        _ => StartupMode::Normal,
    }
}

fn preview_protected_install(args: &[String]) -> bool {
    args.iter().any(|a| a == "--preview") && args.iter().any(|a| a == "--preview-protected-install")
}

fn main() {
    // DLLs load from System32 only, never from the working folder or PATH (both
    // user-controlled when started elevated). The linker flag in build.rs covers imports.
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories};
        let _ = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
    }
    let args: Vec<String> = std::env::args().collect();
    match startup_mode(&args) {
        StartupMode::ElevatedBatch => std::process::exit(backend::elevated_batch(&args[2..])),
        StartupMode::LegacyElevatedUpgrade => std::process::exit(1),
        StartupMode::Normal => {}
    }
    if let Some(code) = selfupdate::early(&args) {
        std::process::exit(code);
    }
    // Shortcuts start Freshet inside its install folder; leave it, so nothing
    // started from here keeps that folder from being replaced or removed.
    let _ = std::env::set_current_dir(freshet_core::process::neutral_dir());
    // `--preview` shows the real window over sample data in a throwaway folder;
    // it never runs winget.
    let preview = args.iter().any(|a| a == "--preview");
    #[cfg(feature = "verify")]
    if args.iter().any(|a| a == "--update-test") {
        std::process::exit(update_test());
    }
    #[cfg(all(windows, feature = "verify", feature = "net"))]
    if args.iter().any(|a| a == "--remove-per-user-test") {
        std::process::exit(selfupdate::remove_per_user_test());
    }
    #[cfg(all(windows, feature = "verify", feature = "net"))]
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
    // 2.2.x shares the single-instance lock, so it is not running now.
    if !preview && selfupdate::remove_per_user() {
        platform::alert("이전 버전(사용자별 설치 2.2.x)을 제거했습니다. 설정과 이력은 그대로입니다.");
    }

    let root = if preview { std::env::temp_dir().join(format!("freshet-preview-{}", std::process::id())) } else { storage::default_root() };
    let storage = Storage::open(&root).unwrap_or_else(|e| fail(&e.to_string()));
    let mut prefs = storage.read_preferences().unwrap_or_else(|e| fail(&e.to_string()));
    let backend: Arc<dyn backend::Backend> = if preview {
        let rows = arg_value(&args, "--rows").and_then(|v| v.parse().ok()).unwrap_or(24);
        let sample = preview::Preview::new(rows, preview_protected_install(&args));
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
    let caption_log = root.join("logs").join("window.log");
    #[cfg(windows)]
    let _ = CAPTION_LOG.set(caption_log.clone());
    slint::Timer::single_shot(Duration::ZERO, move || {
        #[cfg(windows)]
        {
            use slint::winit_030::WinitWindowAccessor;
            let spawn_log = caption_log.clone();
            if let Err(e) = slint::spawn_local(async move {
                let Some(ui) = weak.upgrade() else { return };
                // The first timer can run before winit's resumed event creates the HWND.
                match ui.window().winit_window().await {
                    Ok(window) => drop(window),
                    Err(e) => { log_caption_failure(&caption_log, &format!("winit 창 생성: {e}")); return; }
                }
                let t = ui.global::<Theme>();
                platform::style_title_bar(ui.window(), t.get_bg(), t.get_text(), t.get_dark());
                let caption = ui.as_weak();
                match platform::custom_caption(ui.window(), move |state| {
                    if let Some(ui) = caption.upgrade() {
                        let c = ui.global::<Caption>();
                        c.set_hover(state.hover);
                        c.set_pressed(state.pressed);
                        c.set_active(state.active);
                        c.set_maximized(state.maximized);
                    }
                }) {
                    Ok(()) => ui.global::<Caption>().set_enabled(true),
                    Err(e) => log_caption_failure(&caption_log, &e),
                }
                freshet_core::process::elevated::OWNER_WINDOW.store(platform::window_handle(ui.window()), std::sync::atomic::Ordering::Relaxed);
            }) {
                log_caption_failure(&spawn_log, &format!("창 생성 대기: {e}"));
            }
        }
        #[cfg(not(windows))]
        { let _ = (weak, caption_log); }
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

#[cfg(windows)]
static CAPTION_LOG: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

#[cfg(windows)]
fn log_caption_failure(path: &std::path::Path, reason: &str) {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "제목표시줄 적용 실패: {reason}");
    }
    eprintln!("제목표시줄 적용 실패: {reason}");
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

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn elevated_entry_modes_dispatch_before_ui() {
        assert_eq!(startup_mode(&argv(&["Freshet.exe", "--elevated-batch", "1"])), StartupMode::ElevatedBatch);
        assert_eq!(startup_mode(&argv(&["Freshet.exe", "--elevated-upgrade", "--id", "A"])), StartupMode::LegacyElevatedUpgrade);
        assert_eq!(startup_mode(&argv(&["Freshet.exe", "--preview"])), StartupMode::Normal);
        assert_eq!(startup_mode(&argv(&["Freshet.exe"])), StartupMode::Normal);
    }

    #[test]
    fn protected_install_mock_switch_is_preview_only() {
        assert!(!preview_protected_install(&argv(&["Freshet.exe"])));
        assert!(!preview_protected_install(&argv(&["Freshet.exe", "--preview-protected-install"])));
        assert!(!preview_protected_install(&argv(&["Freshet.exe", "--preview"])));
        assert!(preview_protected_install(&argv(&["Freshet.exe", "--preview", "--preview-protected-install"])));
    }
}
