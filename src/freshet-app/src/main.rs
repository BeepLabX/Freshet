// Freshet 2.0 prototype: the updates screen on mock data, used to judge Slint
// on size, memory, start-up time, Korean text, accessibility and theming.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[allow(dead_code)] // wired into the list with the real data
mod icons;
mod platform;

use std::cell::RefCell;
use std::rc::Rc;

use slint::{Color, ComponentHandle, Model, ModelRc, SharedString, VecModel};

slint::include_modules!();

#[derive(Clone)]
struct Entry {
    pkg: Package,
    bytes: Option<u64>,
}

struct State {
    all: Vec<Entry>,
    visible: Vec<usize>,
    query: String,
}

fn mock_entries(count: usize) -> Vec<Entry> {
    const NAMES: &[(&str, &str, &str)] = &[
        ("Google Chrome", "Google.Chrome", "winget"),
        ("Visual Studio Code", "Microsoft.VisualStudioCode", "winget"),
        ("카카오톡", "Kakao.KakaoTalk", "winget"),
        ("7-Zip", "7zip.7zip", "winget"),
        ("Notepad++", "Notepad++.Notepad++", "winget"),
        ("PowerToys", "Microsoft.PowerToys", "winget"),
        ("반디집", "Bandisoft.Bandizip", "winget"),
        ("Windows Terminal", "9N0DX20HK701", "msstore"),
        ("OBS Studio", "OBSProject.OBSStudio", "winget"),
        ("네이버 웨일", "Naver.Whale", "winget"),
    ];
    const COLORS: &[u32] = &[0x3182F6, 0x477163, 0xA46B14, 0xBE4545, 0x7C4DDB, 0x1D8FA8];
    (0..count)
        .map(|i| {
            let (name, id, source) = NAMES[i % NAMES.len()];
            let round = i / NAMES.len();
            let name = if round == 0 { name.to_string() } else { format!("{name} {}", round + 1) };
            let id = if round == 0 { id.to_string() } else { format!("{id}.{}", round + 1) };
            let bytes = if i % 7 == 3 { None } else { Some(((i as u64 * 37 + 11) % 240 + 2) * 1_048_576) };
            let (status, kind) = match i % 9 {
                4 => ("실행 중 · 종료 필요", 2),
                7 => ("이전 실패", 4),
                _ => ("업데이트 가능", 1),
            };
            let held = i % 11 == 5;
            Entry {
                bytes,
                pkg: Package {
                    icon_letter: name.chars().next().unwrap_or('?').to_string().into(),
                    icon_color: Color::from_argb_encoded(0xFF00_0000 | COLORS[i % COLORS.len()]),
                    name: name.into(),
                    id: id.into(),
                    source: source.into(),
                    installed: format!("{}.{}.{}", 1 + i % 4, i % 10, 100 + i).into(),
                    available: format!("{}.{}.{}", 2 + i % 4, i % 10, 200 + i).into(),
                    size_text: bytes.map(format_size).unwrap_or_else(|| "확인 불가".into()).into(),
                    status: if held { "보류됨".into() } else { status.into() },
                    status_kind: if held { 0 } else { kind },
                    selected: !held && i % 3 == 0,
                    held,
                },
            }
        })
        .collect()
}

fn format_size(bytes: u64) -> String {
    const MB: f64 = 1_048_576.0;
    let mb = bytes as f64 / MB;
    if mb >= 1024.0 { format!("{:.1} GB", mb / 1024.0) } else if mb >= 10.0 { format!("{mb:.0} MB") } else { format!("{mb:.1} MB") }
}

fn refresh_view(ui: &AppWindow, state: &mut State) {
    let q = state.query.trim().to_lowercase();
    state.visible = state
        .all
        .iter()
        .enumerate()
        .filter(|(_, e)| q.is_empty() || e.pkg.name.to_lowercase().contains(&q) || e.pkg.id.to_lowercase().contains(&q))
        .map(|(i, _)| i)
        .collect();
    let rows: Vec<Package> = state.visible.iter().map(|&i| state.all[i].pkg.clone()).collect();
    ui.set_packages(ModelRc::new(VecModel::from(rows)));
    update_summary(ui, state);
}

fn update_summary(ui: &AppWindow, state: &State) {
    let selectable: Vec<&Entry> = state.visible.iter().map(|&i| &state.all[i]).filter(|e| !e.pkg.held).collect();
    let chosen: Vec<&Entry> = state.all.iter().filter(|e| e.pkg.selected && !e.pkg.held).collect();
    let picked_visible = selectable.iter().filter(|e| e.pkg.selected).count();
    ui.set_select_all_state(match picked_visible {
        0 => 0,
        n if n == selectable.len() => 1,
        _ => 2,
    });
    ui.set_available_count(state.all.iter().filter(|e| !e.pkg.held).count() as i32);
    ui.set_selected_label(format!("{}개 선택됨", chosen.len()).into());
    let known: u64 = chosen.iter().filter_map(|e| e.bytes).sum();
    let unknown = chosen.iter().filter(|e| e.bytes.is_none()).count();
    ui.set_size_summary(
        match (chosen.len(), unknown) {
            (0, _) => "예상 다운로드 —".to_string(),
            (_, 0) => format!("예상 다운로드 {}", format_size(known)),
            (n, u) if u == n => "예상 다운로드 확인 불가".to_string(),
            (_, u) => format!("예상 다운로드 {} 이상 · {u}개 확인 불가", format_size(known)),
        }
        .into(),
    );
    ui.set_can_upgrade(!chosen.is_empty());
}

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn main() -> Result<(), slint::PlatformError> {
    let args: Vec<String> = std::env::args().collect();
    let rows = arg_value(&args, "--rows").and_then(|v| v.parse().ok()).unwrap_or(48);

    let ui = AppWindow::new()?;
    let theme = ui.global::<Theme>();
    let look = platform::system_look();
    let dark = match arg_value(&args, "--theme").as_deref() {
        Some("dark") => true,
        Some("light") => false,
        _ => look.dark,
    };
    theme.set_dark(dark);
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
    theme.set_reduce_motion(look.reduce_motion);

    ui.set_computer_name(platform::computer_name().into());
    ui.set_last_scan("마지막 조회 · 시제품 데이터".into());
    ui.set_completed_count(12);
    ui.set_self_update_version("2.0.1".into());
    if let Some(page) = arg_value(&args, "--page").and_then(|v| v.parse().ok()) {
        ui.set_page(page);
    }

    let state = Rc::new(RefCell::new(State { all: mock_entries(rows), visible: Vec::new(), query: String::new() }));
    refresh_view(&ui, &mut state.borrow_mut());

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_toggle(move |row| {
        let (Some(ui), Ok(row)) = (weak.upgrade(), usize::try_from(row)) else { return };
        let mut s = st.borrow_mut();
        let Some(&i) = s.visible.get(row) else { return };
        if s.all[i].pkg.held { return; }
        s.all[i].pkg.selected = !s.all[i].pkg.selected;
        let pkg = s.all[i].pkg.clone();
        ui.get_packages().set_row_data(row, pkg);
        update_summary(&ui, &s);
    });

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_hold(move |row| {
        let (Some(ui), Ok(row)) = (weak.upgrade(), usize::try_from(row)) else { return };
        let mut s = st.borrow_mut();
        let Some(&i) = s.visible.get(row) else { return };
        let p = &mut s.all[i].pkg;
        p.held = !p.held;
        p.selected = false;
        p.status = if p.held { "보류됨".into() } else { "업데이트 가능".into() };
        p.status_kind = if p.held { 0 } else { 1 };
        let pkg = p.clone();
        ui.get_packages().set_row_data(row, pkg);
        update_summary(&ui, &s);
    });

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_select_all(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut s = st.borrow_mut();
        let target = ui.get_select_all_state() != 1;
        let visible = s.visible.clone();
        for i in visible {
            if !s.all[i].pkg.held {
                s.all[i].pkg.selected = target;
            }
        }
        refresh_view(&ui, &mut s);
    });

    let weak = ui.as_weak();
    let st = state.clone();
    ui.on_search(move |text: SharedString| {
        let Some(ui) = weak.upgrade() else { return };
        let mut s = st.borrow_mut();
        s.query = text.to_string();
        refresh_view(&ui, &mut s);
    });

    let weak = ui.as_weak();
    ui.on_refresh(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_status_text("시제품: 실제 winget 조회는 하지 않습니다.".into());
        }
    });
    let weak = ui.as_weak();
    ui.on_upgrade(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_status_text("시제품: 설치는 실행하지 않습니다.".into());
        }
    });
    let weak = ui.as_weak();
    ui.on_self_update(move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_status_text("시제품: 자체 업데이트는 아직 연결되지 않았습니다.".into());
        }
    });

    ui.show()?;
    let weak = ui.as_weak();
    slint::Timer::single_shot(std::time::Duration::ZERO, move || {
        if let Some(ui) = weak.upgrade() {
            let t = ui.global::<Theme>();
            platform::style_title_bar(ui.window(), t.get_bg(), t.get_text(), t.get_dark());
        }
    });

    #[cfg(feature = "verify")]
    if let Some(path) = arg_value(&args, "--snapshot") {
        let weak = ui.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(800), move || {
            if let Some(ui) = weak.upgrade() {
                if let Err(e) = snapshot(&ui, &path) {
                    eprintln!("snapshot failed: {e}");
                    std::process::exit(2);
                }
            }
            let _ = slint::quit_event_loop();
        });
    }

    slint::run_event_loop()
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
