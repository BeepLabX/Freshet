//! The window's controller. It lives on the UI thread; work runs on plain
//! threads that hand results back with `post`.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs::OpenOptions;
use std::io::Write;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Local;
use freshet_core::elevation::{Target, review_rejections};
use freshet_core::engine::Attempt;
use freshet_core::list::{QueueEvent, Tally, UpdateList, run_queue};
use freshet_core::known_issues::{self, KnownIssues};
use freshet_core::model::{AutoHidden, HistoryEntry, InstallUi, Preferences, Tone};
use freshet_core::progress::UpdateProgress;
use freshet_core::sizes::SizeState;
use freshet_core::storage::{self, Storage};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};

use crate::backend::Backend;
use crate::selfupdate::{self, Info, Updater};
use crate::platform;
use crate::{About, AppWindow, Dialog, HiddenRow, History, HistoryRow, Hidden, Review, ReviewRow, Settings, Theme, UpdateRow, Updates};

const STORE: &str = "ms-windows-store://pdp/?ProductId=9NBLGGH4NNS1";
const WINGET_HELP: &str = "https://learn.microsoft.com/windows/package-manager/winget/";
const SIZE_NOTE: &str = " · 추가 다운로드·의존 패키지는 별도입니다.";
/// Why an app that updates itself is hidden, or marked 숨김 권장.
const SELF_UPDATING_NOTE: &str = "이 앱은 스스로 업데이트합니다. Freshet이 winget으로 함께 업데이트하면 앱의 업데이터와 설치 상태가 어긋나 오류가 나거나 앱이 지워질 수 있습니다. 앱을 실행하면 자체 업데이트가 됩니다. 설정의 '스스로 업데이트하는 앱'에서 처리 방식을 바꿀 수 있습니다.";

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs `f` on the controller. A call that arrives while the controller is
/// already in use (a nested OS dialog loop) is dropped rather than panicking.
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| cell.try_borrow_mut().ok().and_then(|mut app| app.as_mut().map(f)))
}

/// Hands `f` to the UI thread.
fn post(f: impl FnOnce(&mut App) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        with_app(f);
    });
}

/// What the dialog's primary button does.
type Action = Box<dyn FnOnce(&mut App)>;

struct Run {
    queue: Vec<usize>,
    progress: Arc<Mutex<UpdateProgress>>,
    started: Instant,
    done: usize,
    /// Failures that showed the app needs administrator rights.
    admin_needed: usize,
    /// The row updating now, and the rows this run updated.
    current: Option<usize>,
    updated: Vec<usize>,
    _timer: slint::Timer,
}

/// What the queue still has to show once its closing scan is back.
struct Finish {
    summary: String,
    restart: usize,
    admin_needed: usize,
    error: Option<String>,
}

pub struct Options {
    pub preview: bool,
    pub system_reduce_motion: bool,
    /// `--theme light|dark`, for screenshots: wins over the setting.
    pub theme: Option<String>,
}

pub struct App {
    ui: AppWindow,
    storage: Storage,
    prefs: Preferences,
    list: UpdateList,
    icons: Vec<Option<(Image, bool)>>,
    history: Vec<HistoryEntry>,
    backend: Arc<dyn Backend>,
    options: Options,
    scanned: bool,
    busy: bool,
    upgrading: bool,
    scan_failed: bool,
    lifetime: Arc<AtomicBool>,
    meta: Option<Arc<AtomicBool>>,
    meta_gen: u64,
    meta_total: usize,
    meta_done: usize,
    stop: Arc<AtomicBool>,
    run: Option<Run>,
    finish: Option<Finish>,
    /// Package IDs the last run in this window tried. Retry offers only its failures;
    /// before any run, every failure the history shows.
    last_run: Option<Vec<String>>,
    rows: Rc<VecModel<UpdateRow>>,
    visible: Vec<usize>,
    log: String,
    log_dirty: bool,
    dialog: Option<Action>,
    /// What the dialog's third button does, when it has one.
    dialog_extra: Option<Action>,
    review: Option<Vec<usize>>,
    /// Which history entries the search shows, in order.
    history_shown: Vec<usize>,
    notes_busy: bool,
    /// The review's eligibility or running-app check hasn't come back yet.
    checking: bool,
    updater: Option<Arc<Updater>>,
    /// A newer Freshet the feed offers, once checked.
    offer: Option<Arc<Info>>,
    /// Whether Freshet knows yet if it can update itself.
    updater_known: bool,
    /// A check is out; true when someone pressed 업데이트 확인 for it.
    update_check: Option<bool>,
    self_updating: bool,
    /// The pre-release setting, read by the updater at every check.
    prerelease: Arc<AtomicBool>,
    _update_timer: slint::Timer,
    notify_timer: slint::Timer,
    _log_timer: slint::Timer,
    /// Apps Freshet advises against updating: the built-in, cached or fetched list.
    known: KnownIssues,
    /// `source/id` of the apps the last scan found updating themselves.
    detected_self_updaters: Vec<String>,
}

fn tone_kind(t: Tone) -> i32 {
    match t {
        Tone::Muted => 0,
        Tone::Accent => 1,
        Tone::Warning => 2,
        Tone::Success => 3,
        Tone::Danger => 4,
    }
}

fn s(text: impl AsRef<str>) -> SharedString {
    text.as_ref().into()
}

/// The status line after Freshet hid apps on its own, if it did.
fn auto_hide_note(done: &AutoHidden) -> Option<String> {
    let mut parts = Vec::new();
    if !done.known.is_empty() {
        parts.push(format!("업데이트하면 문제가 생기는 {}을(를) 숨겼습니다", done.known.join(", ")));
    }
    if !done.self_updating.is_empty() {
        parts.push(format!("스스로 업데이트하는 {}을(를) 숨겼습니다", done.self_updating.join(", ")));
    }
    (!parts.is_empty()).then(|| format!("{}. 숨김 목록에서 이유를 확인하세요.", parts.join(" · ")))
}

fn file_name_safe(text: &str) -> String {
    text.chars().map(|c| if c.is_control() || r#"\/:*?"<>|"#.contains(c) { '_' } else { c }).collect()
}

impl App {
    pub fn install(ui: &AppWindow, storage: Storage, prefs: Preferences, backend: Arc<dyn Backend>, options: Options) {
        let history = storage.read_history();
        let rows = Rc::new(VecModel::default());
        ui.global::<Updates>().set_packages(ModelRc::from(rows.clone()));
        let log_timer = slint::Timer::default();
        log_timer.start(slint::TimerMode::Repeated, Duration::from_millis(300), || {
            with_app(|a| a.flush_log());
        });
        let mut app = App {
            ui: ui.clone_strong(),
            storage,
            prefs,
            list: UpdateList::default(),
            icons: Vec::new(),
            history,
            backend,
            options,
            scanned: false,
            busy: false,
            upgrading: false,
            scan_failed: false,
            lifetime: Arc::new(AtomicBool::new(false)),
            meta: None,
            meta_gen: 0,
            meta_total: 0,
            meta_done: 0,
            stop: Arc::new(AtomicBool::new(false)),
            run: None,
            finish: None,
            last_run: None,
            rows,
            visible: Vec::new(),
            log: String::new(),
            log_dirty: false,
            dialog: None,
            dialog_extra: None,
            review: None,
            history_shown: Vec::new(),
            notes_busy: false,
            checking: false,
            updater: None,
            offer: None,
            updater_known: false,
            update_check: None,
            self_updating: false,
            prerelease: Arc::new(AtomicBool::new(false)),
            _update_timer: slint::Timer::default(),
            notify_timer: slint::Timer::default(),
            _log_timer: log_timer,
            known: KnownIssues::bundled(),
            detected_self_updaters: Vec::new(),
        };
        app.prerelease.store(app.prefs.prerelease_updates, Ordering::Relaxed);
        if !app.options.preview {
            let cached = std::fs::read_to_string(app.storage.root().join(known_issues::CACHE_FILE)).ok();
            app.known = KnownIssues::starting(cached.as_deref());
        }
        APP.with(|cell| *cell.borrow_mut() = Some(app));
        connect(ui);
        with_app(|a| {
            let u = a.ui.global::<Updates>();
            u.set_last_scan(s(&a.prefs.last_scan));
            a.ui.global::<Settings>().set_storage_path(s(a.storage.root().display().to_string()));
            a.ui.set_status_text(s(if a.options.preview { "미리보기 모드 · 실제 업데이트는 실행되지 않습니다" } else { "준비되었습니다" }));
            a.apply_motion();
            a.apply_theme();
            let about = a.ui.global::<About>();
            about.set_version(s(format!("Freshet {}", env!("CARGO_PKG_VERSION"))));
            about.set_note(s(if a.options.preview { "미리보기에서는 Freshet 업데이트를 확인하지 않습니다." } else { "열 때와 6시간마다 자동으로 확인합니다." }));
            a.render_settings();
            a.render_history();
            a.render_hidden();
            a.render_list();
        });
    }

    /// Called once the window is on screen.
    pub fn started() {
        with_app(|a| {
            if a.prefs.scan_on_launch || a.options.preview {
                a.scan(false);
            }
            if !a.options.preview {
                a.start_update_checks();
                a.fetch_known_issues();
            }
        });
    }

    // ---- apps Freshet advises against updating ----

    /// Fetches the current list from the repository, so an app added there is
    /// handled without a new Freshet. Keeps the list it has when offline.
    fn fetch_known_issues(&mut self) {
        #[cfg(feature = "net")]
        {
            let cache = self.storage.root().join(known_issues::CACHE_FILE);
            let lifetime = self.lifetime.clone();
            std::thread::spawn(move || {
                use std::io::Read;
                let mut bytes = Vec::new();
                let read = freshet_core::net::release_download(known_issues::REMOTE_URL).and_then(|r| r.take(known_issues::MAX_BYTES + 1).read_to_end(&mut bytes).map_err(|e| e.to_string()));
                let Some(list) = read.ok().and_then(|_| std::str::from_utf8(&bytes).ok()).and_then(KnownIssues::parse) else {
                    return;
                };
                let _ = std::fs::write(&cache, &bytes);
                if !lifetime.load(Ordering::Relaxed) {
                    post(move |a| a.known_issues_fetched(list));
                }
            });
        }
    }

    #[cfg_attr(not(feature = "net"), allow(dead_code))]
    fn known_issues_fetched(&mut self, list: KnownIssues) {
        if list == self.known {
            return;
        }
        self.known = list;
        // A scan already shown is checked again now; during a run, at the next scan.
        if self.scanned && !self.busy && !self.scan_failed {
            let packages: Vec<_> = self.list.rows.iter().map(|r| r.package.clone()).collect();
            let done = self.apply_auto_hide(&packages);
            if let Some(note) = auto_hide_note(&done) {
                self.ui.set_status_text(s(note));
            }
        }
        self.render_hidden();
        self.render_list();
    }

    fn is_self_updating(&self, p: &freshet_core::model::Package) -> bool {
        let key = p.hold_key();
        self.known.self_updating(p, self.detected_self_updaters.iter().any(|k| freshet_core::table::same_name(k, &key)))
    }

    /// Hides what the list and the setting say to, saves, and updates the rows.
    fn apply_auto_hide(&mut self, packages: &[freshet_core::model::Package]) -> AutoHidden {
        let previous = self.prefs.clone();
        let detected = self.detected_self_updaters.clone();
        let known = self.known.clone();
        let is_self = |p: &freshet_core::model::Package| {
            let key = p.hold_key();
            known.self_updating(p, detected.iter().any(|k| freshet_core::table::same_name(k, &key)))
        };
        let done = self.prefs.auto_hide(packages, &self.known, &is_self);
        if done.changed {
            if !self.options.preview && !self.save_prefs() {
                self.prefs = previous;
                return AutoHidden::default();
            }
            self.list.sync_hidden(&self.prefs);
            self.render_hidden();
        }
        done
    }

    /// The reason an app is hidden, shown on its note icon. Empty for apps the user hid.
    fn hidden_note(&self, h: &freshet_core::model::HiddenPackage) -> String {
        match self.known.find(&h.id, &h.source) {
            Some(k) => k.note.clone(),
            None if self.prefs.hidden_as_self_updating(h) => SELF_UPDATING_NOTE.into(),
            None => String::new(),
        }
    }

    /// Why a listed app had better be hidden: its known issue, or that it updates itself.
    fn advice(&self, p: &freshet_core::model::Package) -> String {
        match self.known.for_package(p) {
            Some(k) => k.note.clone(),
            None if self.is_self_updating(p) => SELF_UPDATING_NOTE.into(),
            None => String::new(),
        }
    }

    fn self_updating_changed(&mut self, choice: i32) {
        let previous = self.prefs.clone();
        if !self.prefs.set_self_updating_apps(if choice == 1 { "keep" } else { "hide" }) {
            return self.render_settings();
        }
        if !self.save_prefs() {
            self.prefs = previous;
            return self.render_settings();
        }
        self.list.sync_hidden(&self.prefs);
        if self.prefs.self_updating_apps == "keep" {
            self.ui.set_status_text(s("스스로 업데이트하는 앱을 목록에 두고 '숨김 권장'으로 표시합니다."));
        } else if self.scanned && !self.busy && !self.scan_failed {
            let packages: Vec<_> = self.list.rows.iter().map(|r| r.package.clone()).collect();
            let done = self.apply_auto_hide(&packages);
            self.ui.set_status_text(s(auto_hide_note(&done).unwrap_or_else(|| "스스로 업데이트하는 앱은 처음 발견할 때 숨김 목록으로 옮깁니다.".into())));
        }
        self.render_settings();
        self.render_hidden();
        self.render_list();
    }

    // ---- Freshet's own updates ----

    /// Checks now and every six hours while the window is open.
    fn start_update_checks(&mut self) {
        let (lifetime, prerelease) = (self.lifetime.clone(), self.prerelease.clone());
        std::thread::spawn(move || {
            let updater = Updater::new(prerelease).map(Arc::new);
            if lifetime.load(Ordering::Relaxed) {
                return;
            }
            post(move |a| {
                a.updater_known = true;
                let pressed = a.update_check.take().is_some_and(|manual| manual);
                if updater.is_none() {
                    if pressed {
                        a.check_for_update(true);
                    }
                    return;
                }
                a.updater = updater;
                a.check_for_update(pressed);
                a._update_timer.start(slint::TimerMode::Repeated, Duration::from_secs(6 * 3600), || {
                    with_app(|a| a.check_for_update(false));
                });
            });
        });
    }

    /// `manual`: someone pressed 업데이트 확인, so the result is shown either way.
    fn check_for_update(&mut self, manual: bool) {
        if self.self_updating {
            return;
        }
        let about = self.ui.global::<About>();
        if manual {
            about.set_check(1);
            about.set_note(s("Freshet 업데이트 목록을 확인하고 있습니다…"));
        }
        if let Some(out) = self.update_check.as_mut() {
            // One check at a time; its answer is shown if anyone pressed.
            *out |= manual;
            return;
        }
        if self.options.preview {
            if manual {
                // No feed in the preview: pretend, so the states can be seen.
                self.update_check = Some(true);
                let found = std::env::var("FRESHET_PREVIEW_UPDATE").ok();
                slint::Timer::single_shot(Duration::from_millis(900), move || {
                    with_app(|a| a.preview_checked(found));
                });
            }
            return;
        }
        let Some(updater) = self.updater.clone() else {
            if !self.updater_known {
                // Still finding out; the answer comes with the first check.
                self.update_check = Some(manual);
            } else if manual {
                about.set_check(3);
                let why = crate::backend::unsafe_install_path();
                about.set_note(s(why.as_deref().unwrap_or("모든 사용자용(MSI)으로 설치한 Freshet에서만 확인할 수 있습니다.")));
            }
            return;
        };
        self.update_check = Some(manual);
        std::thread::spawn(move || {
            let result = updater.check();
            post(move |a| a.update_checked(result.map(|found| found.map(Arc::new))));
        });
    }

    fn update_checked(&mut self, result: Result<Option<Arc<Info>>, String>) {
        let manual = self.update_check.take().unwrap_or(false);
        if self.self_updating {
            return;
        }
        let about = self.ui.global::<About>();
        let when = Local::now().format("%m.%d %H:%M");
        match result {
            Ok(found) => {
                about.set_new_version(s(found.as_deref().map(selfupdate::version).unwrap_or_default()));
                about.set_check(if manual && found.is_none() { 2 } else { 0 });
                about.set_note(s(match (&found, manual) {
                    (Some(_), _) => format!("새 버전이 있습니다 · {when} 확인"),
                    (None, true) => format!("최신 버전입니다 · {when} 확인"),
                    (None, false) => format!("최신 버전 · 마지막 확인 {when} · 6시간마다 자동으로 확인합니다"),
                }));
                self.offer = found;
            }
            // A failed automatic check stays quiet: the next one retries.
            Err(e) if manual => {
                about.set_check(3);
                about.set_note(s(format!("확인하지 못했습니다. 인터넷 연결을 확인한 뒤 다시 눌러 주세요. ({e})")));
            }
            Err(_) => {}
        }
    }

    /// The preview's stand-in for a check: up to date, or the version in FRESHET_PREVIEW_UPDATE.
    fn preview_checked(&mut self, found: Option<String>) {
        self.update_check = None;
        let about = self.ui.global::<About>();
        let when = Local::now().format("%m.%d %H:%M");
        match found {
            Some(v) => {
                about.set_new_version(s(v));
                about.set_check(0);
                about.set_note(s(format!("새 버전이 있습니다 · {when} 확인")));
            }
            None => {
                about.set_check(2);
                about.set_note(s(format!("최신 버전입니다 · {when} 확인")));
            }
        }
    }

    fn self_update(&mut self) {
        if self.options.preview {
            return self.show_dialog("Freshet 업데이트", "미리보기에서는 Freshet을 업데이트하지 않습니다.", "확인", "", None);
        }
        if self.upgrading || self.self_updating {
            return;
        }
        let (Some(updater), Some(info)) = (self.updater.clone(), self.offer.clone()) else {
            return;
        };
        self.self_updating = true;
        self.ui.global::<About>().set_installing(true);
        let version = selfupdate::version(&info);
        self.ui.set_status_text(s(format!("Freshet {version}을 내려받고 있습니다…")));
        let lifetime = self.lifetime.clone();
        std::thread::spawn(move || {
            let (tx, rx) = std::sync::mpsc::channel::<i16>();
            let watcher = std::thread::spawn(move || {
                for p in rx {
                    post(move |a| a.ui.set_status_text(s(format!("Freshet 업데이트를 내려받고 있습니다… {p}%"))));
                }
            });
            let result = updater.download(&info, tx).and_then(|()| {
                // Closed meanwhile: keep the download, apply on a later start.
                if lifetime.load(Ordering::Relaxed) { Err("창이 닫혔습니다.".into()) } else { updater.apply_after_exit(&info) }
            });
            let _ = watcher.join();
            post(move |a| a.self_update_done(result));
        });
    }

    fn self_update_done(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => {
                // The updater waits for this process to exit, then swaps and restarts.
                self.ui.set_status_text(s("Freshet을 다시 시작합니다…"));
                self.lifetime.store(true, Ordering::Relaxed);
                self.cancel_metadata(false);
                let _ = slint::quit_event_loop();
            }
            Err(e) => {
                self.self_updating = false;
                self.ui.global::<About>().set_installing(false);
                self.ui.set_status_text(s("Freshet 업데이트를 마치지 못했습니다."));
                self.show_dialog("Freshet 업데이트", &format!("업데이트를 마치지 못했습니다. 지금 버전을 계속 사용할 수 있고, 설정과 이력은 그대로입니다.\n\n{e}"), "확인", "", None);
            }
        }
    }

    #[cfg(feature = "verify")]
    pub fn is_idle() -> bool {
        with_app(|a| !a.busy && !a.upgrading && a.meta.is_none() && !a.notes_busy && !a.checking).unwrap_or(false)
    }

    /// Screenshot runs only: presses through one flow as a user would.
    #[cfg(feature = "verify")]
    pub fn drive(step: &str) {
        with_app(|a| match step {
            "review" => a.review(),
            "upgrade" => {
                a.review();
                a.review_done(true);
            }
            "detail" => {
                a.ui.set_page(1);
                a.history_detail(0);
            }
            "notes" => a.row_action(0, 3),
            "selfupdate" => {
                a.ui.global::<About>().set_new_version(s("2.1.1"));
                a.ui.set_page(2);
            }
            "checked" => {
                a.ui.set_page(2);
                a.preview_checked(None);
            }
            "aside" => {
                // Filter down to the held and skipped rows, which sit below the fold.
                let ids: Vec<String> = a.list.rows.iter().filter(|r| r.set_aside()).map(|r| r.package.id.clone()).collect();
                if let Some(common) = ids.first() {
                    let word = common.split('.').next().unwrap_or_default().to_string();
                    a.ui.global::<Updates>().set_query(s(word));
                    a.render_list();
                }
            }
            "keep-self-updating" => a.self_updating_changed(1),
            "hidden" => a.ui.set_page(3),
            "search" => {
                a.ui.set_page(1);
                a.ui.global::<History>().set_query(s("실패"));
                a.render_history();
            }
            _ => {}
        });
    }

    fn save_prefs(&mut self) -> bool {
        match self.storage.save_preferences(&self.prefs) {
            Ok(()) => true,
            Err(e) => {
                self.save_failed(e);
                false
            }
        }
    }

    fn save_failed(&mut self, e: std::io::Error) {
        self.show_dialog("저장 오류", &format!("설정을 저장하지 못했습니다: {e}"), "확인", "", None);
    }

    fn show_dialog(&mut self, title: &str, body: &str, primary: &str, secondary: &str, action: Option<Action>) {
        let d = self.ui.global::<Dialog>();
        d.set_title(s(title));
        d.set_body(s(body));
        d.set_primary(s(primary));
        d.set_secondary(s(secondary));
        d.set_extra(s(""));
        d.set_open(true);
        self.dialog = action;
        self.dialog_extra = None;
    }

    /// Adds a third button, left of the others, to the dialog just shown.
    fn add_dialog_extra(&mut self, extra: &str, extra_action: Action) {
        self.ui.global::<Dialog>().set_extra(s(extra));
        self.dialog_extra = Some(extra_action);
    }

    fn open(&mut self, target: &str) {
        if let Err(e) = platform::open(target) {
            self.show_dialog("파일 열기 오류", &e, "확인", "", None);
        }
    }

    /// The look the setting asks for; `--theme` wins, for screenshots.
    fn apply_theme(&self) {
        let choice = self.options.theme.as_deref().unwrap_or(&self.prefs.theme);
        let dark = match choice {
            "dark" => true,
            "light" => false,
            _ => platform::system_look().dark,
        };
        let theme = self.ui.global::<Theme>();
        theme.set_dark(dark);
        platform::style_title_bar(self.ui.window(), theme.get_bg(), theme.get_text(), dark);
    }

    fn apply_motion(&self) {
        self.ui.global::<Theme>().set_reduce_motion(self.options.system_reduce_motion || self.prefs.reduce_motion);
    }

    // ---- rendering ----

    fn row_data(&self, i: usize) -> UpdateRow {
        let r = &self.list.rows[i];
        let p = &r.package;
        let icon = self.icons.get(i).and_then(|x| x.as_ref());
        let state = match &self.run {
            Some(run) if run.current == Some(i) => 1,
            Some(run) if run.updated.contains(&i) => 2,
            _ => 0,
        };
        UpdateRow {
            name: s(&p.name),
            id: s(&p.id),
            source: s(&p.source),
            installed: s(&p.installed),
            available: s(&p.available),
            size_text: s(r.size_text()),
            size_note: s(&r.size_note),
            status: s(&r.status),
            status_kind: tone_kind(r.tone),
            state,
            selected: r.selected,
            held: r.excluded,
            skipped: r.skipped,
            aside: r.set_aside(),
            install_mode: match self.prefs.install_choice(p) {
                Some("silent") => 1,
                Some("interactive") => 2,
                _ => 0,
            },
            admin: self.prefs.runs_elevated(p, r.machine_wide),
            can_select: r.can_select(),
            icon: icon.map(|(img, _)| img.clone()).unwrap_or_default(),
            has_icon: icon.is_some(),
            dark_tile: icon.is_some_and(|(_, dark)| *dark),
            icon_letter: s(p.name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default()),
            advice: s(self.advice(p)),
        }
    }

    fn query(&self) -> String {
        self.ui.global::<Updates>().get_query().trim().to_string()
    }

    /// Rebuilds the visible rows, or refreshes them in place when the set is unchanged.
    fn render_list(&mut self) {
        let visible = self.list.visible(&self.query());
        if visible == self.visible {
            for (row, &i) in visible.iter().enumerate() {
                let data = self.row_data(i);
                if self.rows.row_data(row).as_ref() != Some(&data) {
                    self.rows.set_row_data(row, data);
                }
            }
        } else {
            self.rows.set_vec(visible.iter().map(|&i| self.row_data(i)).collect::<Vec<_>>());
            self.visible = visible;
        }
        self.refresh_counters();
    }

    fn render_row(&mut self, i: usize) {
        if let Some(row) = self.visible.iter().position(|&v| v == i) {
            self.rows.set_row_data(row, self.row_data(i));
        }
    }

    fn refresh_counters(&self) {
        let u = self.ui.global::<Updates>();
        let query = self.query();
        let selected = self.list.selected().len();
        u.set_available_count(s(if !self.scanned || self.scan_failed { "—".to_string() } else { self.list.available_count().to_string() }));
        u.set_completed_count(self.history.iter().filter(|h| h.outcome == "success").count() as i32);
        // Rows the search hides stay selected; say so, or the count looks wrong.
        let outside = if query.is_empty() { 0 } else { self.list.selected().iter().filter(|i| !self.visible.contains(i)).count() };
        u.set_selected_label(s(if outside > 0 { format!("{selected}개 선택됨 · 검색 밖 {outside}개 포함") } else { format!("{selected}개 선택됨") }));
        u.set_size_summary(s(self.list.size_summary()));
        u.set_can_upgrade(!self.busy && !self.scan_failed && selected > 0);
        let selectable = self.visible.iter().any(|&i| self.list.rows[i].can_select());
        u.set_select_all_enabled(!self.busy && selectable);
        u.set_select_all_state(match self.list.header(&query) {
            Some(false) => 0,
            Some(true) => 1,
            None => 2,
        });
        u.set_failed_count(if self.busy { 0 } else { self.list.failed_count(&query, self.last_run.as_deref()) as i32 });
        u.set_can_stop(self.upgrading && !self.stop.load(Ordering::Relaxed) && self.run.is_some());
        if self.visible.is_empty() && !self.busy && !self.scan_failed && self.scanned {
            let searching = !query.is_empty();
            u.set_empty_title(s(if searching { "검색 결과 없음" } else { "표시할 업데이트 없음" }));
            u.set_empty_detail(s(if searching { "이름 또는 패키지 ID를 확인하세요." } else { "숨긴 앱은 숨김 목록에서 확인할 수 있습니다." }));
        }
        self.ui.set_busy(self.busy);
        self.ui.set_upgrading(self.upgrading);
    }

    fn render_history(&mut self) {
        let query = self.ui.global::<History>().get_query().trim().to_lowercase();
        self.history_shown = (0..self.history.len())
            .filter(|&i| {
                let h = &self.history[i];
                query.is_empty() || [h.name.as_str(), h.id.as_str(), &h.outcome_line(), &h.version_change(), &h.when()].iter().any(|f| f.to_lowercase().contains(&query))
            })
            .collect();
        let rows: Vec<HistoryRow> = self
            .history_shown
            .iter()
            .map(|&i| &self.history[i])
            .map(|h| HistoryRow { when: s(h.when()), name: s(&h.name), change: s(h.version_change()), outcome: s(h.outcome_line()), kind: tone_kind(h.tone()), computer: s(&h.computer) })
            .collect();
        self.ui.global::<History>().set_rows(ModelRc::new(VecModel::from(rows)));
        self.refresh_counters();
    }

    fn render_hidden(&self) {
        let rows: Vec<HiddenRow> = self.prefs.hidden_packages.iter().map(|h| HiddenRow { name: s(&h.name), id: s(&h.id), source: s(&h.source), note: s(self.hidden_note(h)) }).collect();
        self.ui.global::<Hidden>().set_rows(ModelRc::new(VecModel::from(rows)));
    }

    fn render_settings(&self) {
        let st = self.ui.global::<Settings>();
        st.set_scan_on_launch(self.prefs.scan_on_launch);
        st.set_reduce_motion(self.prefs.reduce_motion);
        st.set_silent_install(self.prefs.silent_install);
        st.set_prerelease_updates(self.prefs.prerelease_updates);
        st.set_self_updating(i32::from(self.prefs.self_updating_apps == "keep"));
        st.set_theme(match self.prefs.theme.as_str() {
            "light" => 1,
            "dark" => 2,
            _ => 0,
        });
    }

    fn append_log(&mut self, text: &str) {
        self.log.push_str(text);
        if self.log.len() > 120_000 {
            let mut cut = self.log.len() - 90_000;
            while !self.log.is_char_boundary(cut) {
                cut += 1;
            }
            self.log.drain(..cut);
        }
        self.log_dirty = true;
    }

    fn flush_log(&mut self) {
        if self.log_dirty {
            self.log_dirty = false;
            self.ui.global::<Updates>().set_log_text(s(&self.log));
        }
    }

    // ---- scan ----

    fn scan(&mut self, accept_source: bool) {
        if self.busy {
            return;
        }
        self.cancel_metadata(false);
        self.busy = true;
        self.scan_failed = false;
        let u = self.ui.global::<Updates>();
        self.ui.set_status_text(s("winget에서 업데이트 목록을 조회하고 있습니다…"));
        u.set_empty_title(s("업데이트를 확인하고 있습니다"));
        u.set_empty_detail(s("원본과 네트워크 상태에 따라 잠시 걸릴 수 있습니다."));
        self.refresh_counters();

        self.storage.prune_scan_logs(30);
        let file = self.storage.logs().join(format!("scan-{}-{}.log", Local::now().format("%Y%m%d-%H%M%S"), uuid::Uuid::new_v4().simple()));
        let backend = self.backend.clone();
        let lifetime = self.lifetime.clone();
        std::thread::spawn(move || {
            let mut log = OpenOptions::new().create(true).append(true).open(&file).ok();
            if let Some(f) = log.as_mut() {
                let _ = writeln!(f, "Freshet scan · {}", Local::now().to_rfc3339());
            }
            let result = backend.scan(
                accept_source,
                &mut |text| {
                    if let Some(f) = log.as_mut() {
                        let _ = f.write_all(text.as_bytes());
                    }
                    let text = text.to_string();
                    post(move |a| a.append_log(&text));
                },
                &lifetime,
            );
            if lifetime.load(Ordering::Relaxed) {
                return;
            }
            // Which listed apps update themselves: registry and folder reads only.
            let result = result.map(|(scan, command)| {
                let found = backend.self_updating(&scan.packages);
                let keys = scan.packages.iter().zip(found).filter(|(_, on)| *on).map(|(p, _)| p.hold_key()).collect();
                (scan, command, keys)
            });
            let result = result.map_err(|e| e.to_string());
            post(move |a| a.scan_done(result));
        });
    }

    fn scan_done(&mut self, result: Result<(freshet_core::winget::Scan, freshet_core::winget::CommandResult, Vec<String>), String>) {
        let ui = self.ui.clone_strong();
        let u = ui.global::<Updates>();
        match result {
            Ok((scan, command, self_updaters)) => {
                // A newer version than the one skipped shows again.
                let pruned = self.prefs.prune_skips(&scan.packages);
                // Apps whose update is known to break them, and (by the setting) apps
                // that update themselves, are hidden once; unhiding sticks.
                self.detected_self_updaters = self_updaters;
                let is_self = |p: &freshet_core::model::Package| self.is_self_updating(p);
                let hidden = {
                    let mut prefs = self.prefs.clone();
                    let done = prefs.auto_hide(&scan.packages, &self.known, &is_self);
                    self.prefs = prefs;
                    done
                };
                let auto_hidden = hidden.changed;
                self.list = UpdateList::from_scan(scan.packages, &self.prefs, &self.history);
                if let Some(keys) = &scan.machine_wide {
                    self.list.mark_machine_wide(keys);
                }
                self.icons = vec![None; self.list.rows.len()];
                self.scanned = true;
                if self.options.preview && self.run.is_none() && self.finish.is_none() {
                    // Sample selection so the preview shows a working footer.
                    for i in (0..self.list.rows.len()).step_by(3) {
                        self.list.select(i, true);
                    }
                }
                self.prefs.last_scan = Local::now().format("마지막 조회  %m.%d %H:%M").to_string();
                if !self.options.preview || pruned || auto_hidden {
                    self.save_prefs();
                }
                if auto_hidden {
                    self.render_hidden();
                }
                u.set_last_scan(s(&self.prefs.last_scan));
                u.set_winget_missing(false);
                let count = self.list.available_count();
                let mut status = if command.exit_code == 0 || self.list.rows.is_empty() {
                    format!("조회 완료 · {count}개 앱 · {}", Local::now().format("%H:%M"))
                } else {
                    format!("일부 원본 조회에 문제가 있습니다 (0x{:08X}). 실행 로그를 확인하세요.", command.exit_code as u32)
                };
                if let Some(note) = auto_hide_note(&hidden) {
                    status.push_str(&format!(" · {note}"));
                }
                if scan.skipped > 0 {
                    status.push_str(&format!(" · 정보가 잘린 {}개 항목은 안전하게 제외했습니다.", scan.skipped));
                }
                self.ui.set_status_text(s(status));
                u.set_empty_title(s("표시할 업데이트 없음"));
                u.set_empty_detail(s("현재 winget에서 표시하는 업데이트가 없습니다."));
            }
            Err(e) => {
                self.scan_failed = true;
                self.scanned = true;
                u.set_winget_missing(true);
                self.ui.set_status_text(s(&e));
                u.set_empty_title(s("목록을 불러오지 못했습니다"));
                u.set_empty_detail(s("실행 로그와 설정의 원본 약관 항목을 확인하세요."));
                self.append_log(&format!("\n{e}\n"));
            }
        }
        self.busy = false;
        self.visible.clear();
        self.render_list();
        if let Some(finish) = self.finish.take() {
            self.finish_queue(finish);
        }
        if !self.scan_failed && !self.upgrading {
            self.start_metadata();
        }
    }

    // ---- sizes and icons ----

    fn cancel_metadata(&mut self, show: bool) {
        self.meta_gen += 1;
        if let Some(flag) = self.meta.take() {
            flag.store(true, Ordering::Relaxed);
            if show {
                self.ui.global::<Updates>().set_metadata_label(s("용량 조회를 중지했습니다. 새로고침하면 다시 조회합니다."));
            }
        }
    }

    fn start_metadata(&mut self) {
        self.cancel_metadata(false);
        let targets: Vec<usize> = (0..self.list.rows.len()).filter(|&i| !self.list.rows[i].hidden).collect();
        let u = self.ui.global::<Updates>();
        if targets.is_empty() {
            u.set_metadata_label(s(format!("설치 파일 예상 용량{SIZE_NOTE}")));
            return;
        }
        let batch = self.meta_gen;
        let flag = Arc::new(AtomicBool::new(false));
        self.meta = Some(flag.clone());
        let sizes: VecDeque<_> = targets.iter().filter(|&&i| self.list.rows[i].size == SizeState::Pending).map(|&i| (i, self.list.rows[i].package.clone())).collect();
        let icons: Vec<_> = targets.iter().filter(|&&i| self.icons.get(i).is_some_and(|x| x.is_none())).map(|&i| (i, self.list.rows[i].package.clone())).collect();
        self.meta_total = targets.len();
        self.meta_done = targets.iter().filter(|&&i| self.list.rows[i].size != SizeState::Pending).count();
        u.set_metadata_label(s("앱 아이콘과 예상 용량을 조회하고 있습니다…"));

        let workers = 3.min(sizes.len().max(1));
        let left = Arc::new(AtomicUsize::new(workers + 1));
        let finish = {
            let left = left.clone();
            let flag = flag.clone();
            move || {
                if left.fetch_sub(1, Ordering::AcqRel) == 1 {
                    let cancelled = flag.load(Ordering::Relaxed);
                    post(move |a| a.metadata_done(batch, cancelled));
                }
            }
        };
        let queue = Arc::new(Mutex::new(sizes));
        for _ in 0..workers {
            let (queue, backend, flag, finish) = (queue.clone(), self.backend.clone(), flag.clone(), finish.clone());
            std::thread::spawn(move || {
                while !flag.load(Ordering::Relaxed) {
                    let Some((i, p)) = queue.lock().unwrap().pop_front() else {
                        break;
                    };
                    if let Ok(estimate) = backend.estimate(&p, &flag) {
                        let id = p.id.clone();
                        post(move |a| a.size_done(batch, i, &id, estimate.bytes, estimate.note));
                    }
                }
                finish();
            });
        }
        let backend = self.backend.clone();
        std::thread::spawn(move || {
            let packages: Vec<_> = icons.iter().map(|(_, p)| p.clone()).collect();
            let loaded = backend.icons(&packages, &|| flag.load(Ordering::Relaxed));
            let found: Vec<_> = icons.into_iter().zip(loaded).filter_map(|((i, p), icon)| icon.map(|icon| (i, p.id, icon))).collect();
            if !found.is_empty() {
                post(move |a| a.icons_done(batch, found));
            }
            finish();
        });
    }

    fn size_done(&mut self, batch: u64, i: usize, id: &str, bytes: Option<u64>, note: String) {
        if batch != self.meta_gen {
            return;
        }
        let Some(row) = self.list.rows.get_mut(i).filter(|r| r.package.id == id) else {
            return;
        };
        row.size = bytes.map_or(SizeState::Unavailable, SizeState::Known);
        row.size_note = note;
        self.meta_done += 1;
        self.ui.global::<Updates>().set_metadata_label(s(format!("예상 용량 확인 {}/{}{SIZE_NOTE}", self.meta_done, self.meta_total)));
        self.render_row(i);
        self.refresh_counters();
    }

    fn icons_done(&mut self, batch: u64, found: Vec<(usize, String, crate::icons::Icon)>) {
        if batch != self.meta_gen {
            return;
        }
        for (i, id, icon) in found {
            if self.list.rows.get(i).is_some_and(|r| r.package.id == id) {
                self.icons[i] = Some((Image::from_rgba8(icon.pixels), icon.dark_tile));
                self.render_row(i);
            }
        }
    }

    fn metadata_done(&mut self, batch: u64, cancelled: bool) {
        if batch != self.meta_gen {
            return;
        }
        self.meta = None;
        let targets: Vec<_> = self.list.rows.iter().filter(|r| !r.hidden).collect();
        let known = targets.iter().filter(|r| matches!(r.size, SizeState::Known(_))).count();
        self.ui.global::<Updates>().set_metadata_label(s(if cancelled {
            "용량 조회를 중지했습니다. 새로고침하면 다시 조회합니다.".to_string()
        } else {
            format!("설치 파일 용량 {known}/{}개 확인{SIZE_NOTE}", targets.len())
        }));
    }

    // ---- selection ----

    fn row_index(&self, row: i32) -> Option<usize> {
        usize::try_from(row).ok().and_then(|r| self.visible.get(r).copied())
    }

    fn toggle(&mut self, row: i32) {
        if self.busy {
            return;
        }
        if let Some(i) = self.row_index(row) {
            let selected = !self.list.rows[i].selected;
            self.list.select(i, selected);
            self.render_row(i);
            self.refresh_counters();
        }
    }

    fn select_all(&mut self) {
        if self.busy {
            return;
        }
        self.list.toggle_all(&self.query());
        self.render_list();
    }

    /// The row menu: 0 hold, 1 hide, 2 skip this version, 3 change notes,
    /// 4/5/6 installer window follows the setting / hidden / shown,
    /// 7 install with administrator rights on or off.
    fn row_action(&mut self, row: i32, action: i32) {
        let Some(i) = self.row_index(row).filter(|_| !self.busy) else {
            return;
        };
        if action == 3 {
            return self.change_notes(i);
        }
        if action == 7 {
            let p = self.list.rows[i].package.clone();
            let machine_wide = self.list.rows[i].machine_wide;
            let on = !self.prefs.runs_elevated(&p, machine_wide);
            self.set_admin(&p, machine_wide, on);
            self.ui.set_status_text(s(if on {
                format!("{}은(는) 다음 업데이트부터 관리자 권한으로 설치합니다. 시작할 때 Windows 권한 확인 창이 뜹니다.", p.name)
            } else if machine_wide {
                format!("{}은(는) 이제 일반 권한으로 설치합니다. 모든 사용자용으로 설치된 앱이라 실패할 수 있습니다.", p.name)
            } else {
                format!("{}은(는) 이제 일반 권한으로 설치합니다.", p.name)
            }));
            return self.render_list();
        }
        let storage = &self.storage;
        let mut save = |p: &Preferences| storage.save_preferences(p);
        let result = match action {
            0 => self.list.toggle_hold(i, &mut self.prefs, &mut save),
            1 => self.list.hide(i, &mut self.prefs, &mut save),
            2 => self.list.toggle_skip(i, &mut self.prefs, &mut save),
            4 => self.list.set_install_choice(i, None, &mut self.prefs, &mut save),
            5 => self.list.set_install_choice(i, Some("silent"), &mut self.prefs, &mut save),
            6 => self.list.set_install_choice(i, Some("interactive"), &mut self.prefs, &mut save),
            _ => return,
        };
        if let Err(e) = result {
            self.save_failed(e);
        }
        if action == 1 {
            self.render_hidden();
        }
        self.render_list();
    }

    /// Turns administrator rights on or off for `p` and saves the choice.
    fn set_admin(&mut self, p: &freshet_core::model::Package, machine_wide: bool, on: bool) {
        let previous = self.prefs.clone();
        if self.prefs.set_elevated(p, machine_wide, on) && !self.save_prefs() {
            self.prefs = previous;
        }
    }

    fn select_failed(&mut self) {
        if self.busy {
            return;
        }
        let n = self.list.select_failed(&self.query(), self.last_run.as_deref());
        self.ui.set_status_text(s(format!("실패한 앱 {n}개를 다시 선택했습니다.")));
        self.render_list();
    }

    fn change_notes(&mut self, i: usize) {
        if self.notes_busy {
            return;
        }
        self.notes_busy = true;
        let p = self.list.rows[i].package.clone();
        self.ui.set_status_text(s(format!("{} {} 변경 내역을 불러오고 있습니다…", p.name, p.available)));
        let (backend, lifetime) = (self.backend.clone(), self.lifetime.clone());
        std::thread::spawn(move || {
            let result = backend.show(&p, &lifetime).map_err(|e| e.to_string());
            post(move |a| a.notes_done(p, result));
        });
    }

    fn notes_done(&mut self, p: freshet_core::model::Package, result: Result<freshet_core::winget::CommandResult, String>) {
        self.notes_busy = false;
        self.ui.set_status_text(s("준비되었습니다"));
        let title = format!("{} {} 변경 내역", p.name, p.available);
        let output = match result {
            Ok(r) if r.exit_code == 0 => r.output,
            Ok(r) => {
                return self.show_dialog(&title, &format!("winget에서 정보를 받지 못했습니다 (0x{:08X}).\n\n{}", r.exit_code as u32, r.output.trim()), "닫기", "", None);
            }
            Err(e) => {
                return self.show_dialog(&title, &format!("winget에서 정보를 받지 못했습니다.\n\n{e}"), "닫기", "", None);
            }
        };
        let notes = freshet_core::notes::parse(&output);
        let mut body = if notes.raw {
            format!("패키지 정보에 변경 내역이 없습니다. winget이 보여 준 정보입니다.\n\n{}", notes.text)
        } else if notes.text.is_empty() {
            "변경 내역은 웹 페이지에서 확인할 수 있습니다.".to_string()
        } else {
            notes.text
        };
        if let Some(url) = &notes.url {
            body.push_str(&format!("\n\n{url}"));
        }
        match notes.url {
            Some(url) => {
                let url = url.to_string();
                self.show_dialog(&title, &body, "웹에서 보기", "닫기", Some(Box::new(move |a: &mut App| a.open(&url))));
            }
            None => self.show_dialog(&title, &body, "닫기", "", None),
        }
    }

    fn restore(&mut self, index: Option<usize>) {
        if self.busy {
            return;
        }
        let entries = match index {
            Some(i) => self.prefs.hidden_packages.get(i).cloned().into_iter().collect(),
            None => self.prefs.hidden_packages.clone(),
        };
        if entries.is_empty() {
            return;
        }
        let storage = &self.storage;
        if let Err(e) = self.list.restore_hidden(&entries, &mut self.prefs, &mut |p| storage.save_preferences(p)) {
            self.save_failed(e);
            return;
        }
        self.ui.set_status_text(s("숨김 해제 완료 · 목록에 없는 앱은 새로고침으로 확인하세요."));
        self.render_hidden();
        self.render_list();
        if self.list.rows.iter().any(|r| !r.hidden && r.size == SizeState::Pending) {
            self.start_metadata();
        }
    }

    fn clear_holds(&mut self) {
        if self.busy {
            return;
        }
        let storage = &self.storage;
        if let Err(e) = self.list.clear_holds(&mut self.prefs, &mut |p| storage.save_preferences(p)) {
            self.save_failed(e);
            return;
        }
        self.ui.set_status_text(s("보류 목록을 초기화했습니다."));
        self.render_list();
    }

    // ---- the update queue ----

    fn elevated_target(&self, row: &freshet_core::list::Row) -> Target {
        Target::new(&row.package, &Attempt::plain(self.prefs.install_ui(&row.package)))
    }

    fn review_selection(&self) -> Vec<(usize, Option<Target>)> {
        self.list.selected().into_iter().map(|i| {
            let row = &self.list.rows[i];
            let target = self.prefs.runs_elevated(&row.package, row.machine_wide).then(|| self.elevated_target(row));
            (i, target)
        }).collect()
    }

    fn review(&mut self) {
        if self.busy || self.scan_failed || self.checking {
            return;
        }
        let selection = self.review_selection();
        if selection.is_empty() {
            return;
        }
        let backend = self.backend.clone();
        if self.options.preview || selection.iter().all(|(_, target)| target.is_none()) {
            let excluded = review_rejections(&selection, |target| backend.check_elevation(target));
            self.review_checked(selection, excluded);
            return;
        }
        if let Err(error) = backend.elevation_allowed() {
            let reason = error.to_string();
            let excluded = review_rejections(&selection, |_| Err(reason.clone().into()));
            self.review_checked(selection, excluded);
            return;
        }
        self.checking = true;
        self.ui.set_status_text(s("관리자 권한 업데이트의 설치 범위와 버전을 확인하고 있습니다…"));
        std::thread::spawn(move || {
            let excluded = review_rejections(&selection, |target| backend.check_elevation(target));
            post(move |a| {
                a.checking = false;
                if !a.busy && !a.scan_failed {
                    a.ui.set_status_text(s("준비되었습니다"));
                    a.review_checked(selection, excluded);
                }
            });
        });
    }

    fn review_checked(&mut self, selection: Vec<(usize, Option<Target>)>, excluded: Vec<(usize, String)>) {
        if self.busy || self.scan_failed || selection != self.review_selection() {
            return;
        }
        if excluded.is_empty() {
            self.open_review(selection.into_iter().map(|(i, _)| i).collect());
        } else {
            let body = excluded.iter().map(|(i, error)| {
                let row = &mut self.list.rows[*i];
                row.selected = false;
                format!("{} · {error}", row.package.name)
            }).collect::<Vec<_>>().join("\n");
            self.render_list();
            let body = format!("다음 앱을 선택에서 제외했습니다.\n\n{body}");
            if excluded.len() == selection.len() {
                self.show_dialog("업데이트할 수 없는 앱", &body, "확인", "", None);
            } else {
                let remaining = self.review_selection();
                self.show_dialog("업데이트할 수 없는 앱", &body, "나머지 앱 확인", "닫기", Some(Box::new(move |a| a.review_checked(remaining, Vec::new()))));
            }
        }
    }

    fn open_review(&mut self, selected: Vec<usize>) {
        let rows: Vec<ReviewRow> = selected
            .iter()
            .map(|&i| {
                let r = &self.list.rows[i];
                let p = &r.package;
                let mode = match self.prefs.install_choice(p).map(|_| self.prefs.install_ui(p)) {
                    Some(InstallUi::Interactive) => "설치 창 표시 (이 앱 설정)",
                    Some(InstallUi::Silent) => "설치 창 숨김 (이 앱 설정)",
                    _ => "",
                };
                ReviewRow { name: s(&p.name), change: s(format!("{}  →  {}", p.installed, p.available)), detail: s(format!("{}  ·  {}", p.id, p.source)), size_text: s(r.size_text()), mode_text: s(mode), running: false, admin: self.prefs.runs_elevated(p, r.machine_wide) }
            })
            .collect();
        let r = self.ui.global::<Review>();
        r.set_title(s(format!("{}개 앱을 업데이트합니다", selected.len())));
        r.set_rows(ModelRc::new(VecModel::from(rows)));
        r.set_summary(s(self.list.size_summary()));
        let elevated: Vec<&freshet_core::list::Row> = selected.iter().map(|&i| &self.list.rows[i]).filter(|r| self.prefs.runs_elevated(&r.package, r.machine_wide)).collect();
        let admin = elevated.len();
        let machine = elevated.iter().filter(|r| r.machine_wide).count();
        let why = if machine > 0 { format!(" (모든 사용자용으로 설치된 앱 {machine}개 포함)") } else { String::new() };
        r.set_admin_note(s(if admin == 0 {
            String::new()
        } else {
            let store = if elevated.iter().any(|row| row.package.source.eq_ignore_ascii_case("msstore")) {
                " Microsoft Store 앱은 설치 시점의 최신 버전으로 업데이트합니다."
            } else {
                ""
            };
            format!("관리자 권한이 필요한 앱 {admin}개{why} · 시작할 때 Windows에서 한 번 승인합니다. 거부하면 해당 앱은 취소되고 일반 권한 앱은 계속 업데이트합니다.{store}")
        }));
        r.set_running_note(s("실행 중인 앱을 확인하고 있습니다…"));
        r.set_agreed(false);
        r.set_open(true);
        let packages: Vec<_> = selected.iter().map(|&i| self.list.rows[i].package.clone()).collect();
        self.review = Some(selected.clone());
        self.checking = true;
        let backend = self.backend.clone();
        std::thread::spawn(move || {
            let running = backend.running(&packages);
            post(move |a| a.running_done(&selected, running));
        });
    }

    fn running_done(&mut self, queue: &[usize], running: Vec<bool>) {
        self.checking = false;
        // Only for the review it was started for.
        if self.review.as_deref() != Some(queue) {
            return;
        }
        let r = self.ui.global::<Review>();
        let rows = r.get_rows();
        for (k, &on) in running.iter().enumerate() {
            if let Some(mut row) = rows.row_data(k).filter(|_| on) {
                row.running = true;
                rows.set_row_data(k, row);
            }
        }
        let n = running.iter().filter(|&&on| on).count();
        r.set_running_note(s(if n == 0 {
            "실행 중인 앱은 보이지 않습니다. 설치 프로그램이 창을 표시할 수는 있습니다.".to_string()
        } else {
            format!("실행 중으로 보이는 앱 {n}개: 설치 중 종료되거나 재시작이 필요할 수 있습니다. 작업을 저장하고 닫은 뒤 시작하세요.")
        }));
    }

    fn review_done(&mut self, start: bool) {
        self.ui.global::<Review>().set_open(false);
        if let Some(queue) = self.review.take().filter(|_| start) {
            self.run_queue(queue);
        }
    }

    fn run_queue(&mut self, queue: Vec<usize>) {
        if self.busy || queue.is_empty() {
            return;
        }
        self.cancel_metadata(true);
        for r in self.list.rows.iter_mut().filter(|r| r.size == SizeState::Pending) {
            r.size = SizeState::Unavailable;
            r.size_note = "업데이트를 시작하여 용량 조회를 중지했습니다. 새로고침하면 다시 조회합니다.".into();
        }
        self.busy = true;
        self.upgrading = true;
        self.stop.store(false, Ordering::Relaxed);
        for &i in &queue {
            self.list.rows[i].set_status("대기 중", Tone::Accent);
        }
        let u = self.ui.global::<Updates>();
        u.set_run_visible(true);
        u.set_run_dismissable(false);
        u.set_run_progress(0.0);
        u.set_run_title(s(""));
        u.set_run_stage(s("준비 중"));
        u.set_run_detail(s(""));

        let progress = Arc::new(Mutex::new(UpdateProgress::default()));
        let timer = slint::Timer::default();
        timer.start(slint::TimerMode::Repeated, Duration::from_millis(250), || {
            with_app(|a| a.render_progress());
        });
        let packages: Vec<_> = queue.iter().map(|&i| self.list.rows[i].package.clone()).collect();
        self.last_run = Some(packages.iter().map(|p| p.id.clone()).collect());
        platform::clear_notification(self.ui.window());
        platform::taskbar_progress(self.ui.window(), Some((0, packages.len() as u64)));
        let elevated: std::collections::HashSet<String> = queue
            .iter()
            .map(|&i| &self.list.rows[i])
            .filter(|r| self.prefs.runs_elevated(&r.package, r.machine_wide))
            .map(|r| r.package.hold_key())
            .collect();
        let machine_wide: std::collections::HashSet<String> = queue.iter().map(|&i| &self.list.rows[i]).filter(|r| r.machine_wide).map(|r| r.package.hold_key()).collect();
        self.run = Some(Run { queue, progress: progress.clone(), started: Instant::now(), done: 0, admin_needed: 0, current: None, updated: Vec::new(), _timer: timer });
        self.render_list();

        // A package whose latest attempt failed or was cancelled: this run is its retry.
        let retries: std::collections::HashMap<String, String> = packages
            .iter()
            .filter_map(|p| {
                let last = self.history.iter().filter(|h| h.id.eq_ignore_ascii_case(&p.id) && h.source.eq_ignore_ascii_case(&p.source)).max_by_key(|h| h.started)?;
                matches!(last.outcome.as_str(), "failed" | "cancelled").then(|| (p.hold_key(), last.record_id.clone()))
            })
            .collect();
        let (storage, backend, stop, prefs) = (self.storage.clone(), self.backend.clone(), self.stop.clone(), self.prefs.clone());
        std::thread::spawn(move || {
            let current = std::cell::Cell::new(0usize);
            let attempt = |p: &freshet_core::model::Package| Attempt {
                ui: prefs.install_ui(p),
                elevated: elevated.contains(&p.hold_key()),
                machine_wide: machine_wide.contains(&p.hold_key()),
                retry_of: retries.get(&p.hold_key()).cloned().unwrap_or_default(),
            };
            let (tally, error) = run_queue(&storage, backend.commands(), &packages, &attempt, &stop, &|| backend.delay(), &mut |event| match event {
                QueueEvent::AwaitingElevation => {
                    progress.lock().unwrap().awaiting_elevation();
                    post(|a| a.render_progress());
                }
                QueueEvent::Next(k) => {
                    current.set(k);
                    *progress.lock().unwrap() = UpdateProgress::default();
                    post(move |a| a.queue_next(k));
                }
                QueueEvent::Started(h) => {
                    let h = h.clone();
                    post(move |a| a.history_changed(h));
                }
                QueueEvent::Progress(text) => {
                    progress.lock().unwrap().feed(text);
                    let text = text.to_string();
                    post(move |a| a.append_log(&text));
                }
                QueueEvent::Verifying => {
                    progress.lock().unwrap().verify();
                    let k = current.get();
                    post(move |a| a.queue_verifying(k));
                }
                QueueEvent::Finished(k, h) => {
                    let h = h.clone();
                    post(move |a| a.queue_finished(k, h));
                }
            });
            post(move |a| a.queue_done(tally, error));
        });
    }

    fn queue_row(&self, k: usize) -> Option<usize> {
        self.run.as_ref().and_then(|r| r.queue.get(k).copied())
    }

    fn render_progress(&self) {
        let Some(run) = &self.run else { return };
        let u = self.ui.global::<Updates>();
        let elapsed = run.started.elapsed();
        u.set_run_elapsed(s(format!("{:02}:{:02} 경과", elapsed.as_secs() / 60, elapsed.as_secs() % 60)));
        let (phase, mut detail) = run.progress.lock().unwrap().snapshot();
        if elapsed.as_secs() >= 45 && phase == "설치 중" {
            detail.push_str(" 오래 걸리면 작업 표시줄의 설치 창이나 앱 종료 요청을 확인하세요.");
        }
        u.set_run_stage(s(phase));
        u.set_run_detail(s(detail));
    }

    fn queue_next(&mut self, k: usize) {
        let Some(i) = self.queue_row(k) else { return };
        let total = self.run.as_ref().map_or(0, |r| r.queue.len());
        if let Some(run) = self.run.as_mut() {
            run.started = Instant::now();
            run.current = Some(i);
        }
        self.list.rows[i].set_status("업데이트 중…", Tone::Accent);
        let name = self.list.rows[i].package.name.clone();
        let u = self.ui.global::<Updates>();
        u.set_run_icon(self.icons.get(i).and_then(|x| x.as_ref()).map(|(img, _)| img.clone()).unwrap_or_default());
        u.set_run_title(s(format!("{name}  ·  {}/{total}", k + 1)));
        u.set_queue_label(s(format!("{} / {total}  ·  {name}", k + 1)));
        self.ui.set_status_text(s(format!("{name} 업데이트 중 · 설치가 완료될 때까지 기다려 주세요.")));
        self.render_row(i);
        self.render_progress();
    }

    fn queue_verifying(&mut self, k: usize) {
        let Some(i) = self.queue_row(k) else { return };
        self.render_progress();
        self.ui.set_status_text(s(format!("{} 설치 버전을 다시 확인하고 있습니다…", self.list.rows[i].package.name)));
    }

    fn history_changed(&mut self, h: HistoryEntry) {
        match self.history.iter_mut().find(|x| x.record_id == h.record_id) {
            Some(x) => *x = h,
            None => self.history.insert(0, h),
        }
        self.render_history();
    }

    fn queue_finished(&mut self, k: usize, h: HistoryEntry) {
        let Some(i) = self.queue_row(k) else { return };
        if h.needed_admin() {
            let p = self.list.rows[i].package.clone();
            let machine_wide = self.list.rows[i].machine_wide;
            self.set_admin(&p, machine_wide, true);
            if let Some(run) = self.run.as_mut() {
                run.admin_needed += 1;
            }
        }
        self.list.rows[i].set_outcome(&h);
        self.list.rows[i].selected = false;
        let updated = h.outcome == "success";
        self.history_changed(h);
        if let Some(run) = self.run.as_mut() {
            run.current = None;
            if updated {
                run.updated.push(i);
            }
            run.done += 1;
            let p = run.done as f32 / run.queue.len() as f32;
            self.ui.global::<Updates>().set_run_progress(p);
            platform::taskbar_progress(self.ui.window(), Some((run.done as u64, run.queue.len() as u64)));
        }
        self.render_row(i);
        self.refresh_counters();
    }

    fn queue_done(&mut self, tally: Tally, error: Option<String>) {
        let admin_needed = self.run.take().map_or(0, |r| r.admin_needed);
        if let Some(e) = &error {
            self.scan_failed = true;
            self.append_log(&format!("\n{e}\n"));
        }
        let summary = tally.summary();
        let u = self.ui.global::<Updates>();
        u.set_queue_label(s(&summary));
        u.set_run_title(s("업데이트 결과"));
        u.set_run_elapsed(s(""));
        u.set_run_stage(s("최신 목록 확인 중…"));
        u.set_run_detail(s(&summary));
        self.busy = false;
        // Closing stays blocked until the closing scan is back.
        self.finish = Some(Finish { summary, restart: tally.restart, admin_needed, error });
        self.scan(false);
    }

    fn finish_queue(&mut self, f: Finish) {
        self.upgrading = false;
        let u = self.ui.global::<Updates>();
        u.set_run_dismissable(true);
        u.set_run_stage(s(if self.scan_failed { "목록 새로고침 실패 · 새로고침으로 다시 확인하세요" } else { "목록 자동 새로고침 완료" }));
        let detail = f.error.clone().unwrap_or_else(|| {
            let mut d = f.summary.clone()
                + if f.restart > 0 {
                    "\n앱 재시작이 필요한 항목은 목록에 남습니다. 해당 앱을 완전히 종료하고 다시 연 뒤 새로고침하세요."
                } else {
                    "\n상세 결과와 원본 로그는 업데이트 이력에서 확인할 수 있습니다."
                };
            if f.admin_needed > 0 {
                d.push_str(&format!(
                    "\n관리자 권한이 필요한 앱 {}개는 기억해 두었습니다. ‘실패한 앱 다시 선택’ 후 업데이트하면 그 앱만 관리자 권한으로 설치합니다.",
                    f.admin_needed
                ));
            }
            d
        });
        u.set_run_detail(s(detail));
        platform::taskbar_progress(self.ui.window(), None);
        platform::attention(self.ui.window());
        // Only while another window is in front; the notification-area icon it needs goes after a minute.
        if platform::notify(self.ui.window(), "Freshet 업데이트가 끝났습니다", f.error.as_deref().unwrap_or(&f.summary)) {
            self.notify_timer.start(slint::TimerMode::SingleShot, Duration::from_secs(60), || {
                with_app(|a| platform::clear_notification(a.ui.window()));
            });
        }
        if !self.scan_failed {
            self.ui.set_status_text(s(f.error.unwrap_or_else(|| format!("최신 목록을 반영했습니다 · 남은 업데이트 {}개", self.list.available_count()))));
        }
        self.refresh_counters();
        self.start_metadata();
    }

    fn stop_queue(&mut self) {
        if !self.upgrading || self.run.is_none() {
            return;
        }
        self.stop.store(true, Ordering::Relaxed);
        self.ui.set_status_text(s("현재 앱의 설치와 버전 확인이 끝나면 나머지 대기열을 중지합니다."));
        self.refresh_counters();
    }

    // ---- settings and history ----

    fn setting_changed(&mut self, kind: i32, value: bool) {
        let previous = self.prefs.clone();
        match kind {
            0 => self.prefs.scan_on_launch = value,
            1 => self.prefs.reduce_motion = value,
            2 => self.prefs.silent_install = value,
            3 => self.prefs.prerelease_updates = value,
            _ => return,
        }
        if !self.save_prefs() {
            self.prefs = previous;
        }
        if kind == 3 && self.prerelease.swap(self.prefs.prerelease_updates, Ordering::Relaxed) != self.prefs.prerelease_updates {
            // An offer from the other channel no longer applies; look again now.
            if !self.self_updating {
                self.offer = None;
                self.ui.global::<About>().set_new_version(s(""));
            }
            self.check_for_update(false);
        }
        self.apply_motion();
        self.render_settings();
    }

    fn theme_changed(&mut self, choice: i32) {
        let previous = self.prefs.clone();
        self.prefs.theme = match choice {
            1 => "light",
            2 => "dark",
            _ => "system",
        }
        .into();
        if !self.save_prefs() {
            self.prefs = previous;
        }
        self.apply_theme();
        self.render_settings();
    }

    fn source_agreement(&mut self) {
        if self.busy {
            return;
        }
        let body = "winget 원본 약관에 동의하고 조회할까요?\n\nMicrosoft Store 원본은 서비스 약관 동의와 기기의 두 자리 국가/지역 코드 전송을 요구할 수 있습니다. 첫 조회의 원본 로그에서 안내된 약관을 확인하세요.\n\n이 작업은 앱을 설치하거나 업데이트하지 않습니다.";
        self.show_dialog("원본 약관 동의", body, "동의하고 조회", "취소", Some(Box::new(|a: &mut App| {
            a.ui.set_page(0);
            a.scan(true);
        })));
    }

    fn history_detail(&mut self, index: i32) {
        let Some(h) = usize::try_from(index).ok().and_then(|i| self.history_shown.get(i)).and_then(|&i| self.history.get(i)).cloned() else {
            return;
        };
        let local = |t: chrono::DateTime<chrono::FixedOffset>| t.with_timezone(&Local).format("%Y-%m-%d %H:%M:%S").to_string();
        let code = h.exit_code.map_or("없음".to_string(), |c| format!("0x{:08X}", c as u32));
        let lead = h.failure().map_or(String::new(), |r| {
            let why = if r.short.is_empty() { "확인되지 않음".to_string() } else { r.short.to_string() };
            format!("실패 이유: {why}\n다음 할 일: {}\n\n", r.next)
        });
        let mut notes = String::new();
        if h.elevated {
            notes.push_str("권한: 관리자 권한으로 실행\n");
        }
        if let Some(first) = (!h.retry_of.is_empty()).then(|| self.history.iter().find(|x| x.record_id == h.retry_of)).flatten() {
            notes.push_str(&format!("다시 시도한 기록: {} · {}\n", first.when(), first.outcome_line()));
        }
        let body = format!(
            "{lead}{}\n{}  ·  {}\n\n시작: {}\n종료: {}\n이전: {}\n목표: {}\n확인: {}\n결과: {}\n종료 코드: {code}\n{notes}\n{}",
            h.name,
            h.id,
            h.source,
            local(h.started),
            h.finished.map(local).unwrap_or_default(),
            h.before,
            h.target,
            if h.after.is_empty() { "확인되지 않음" } else { &h.after },
            h.outcome_text(),
            h.detail
        );
        let log = h.log_file.clone();
        let action: Option<Action> = (!log.is_empty() && std::path::Path::new(&log).is_file()).then(|| Box::new(move |a: &mut App| a.open(&log)) as Action);
        let (primary, secondary) = if action.is_some() { ("원본 로그 열기", "닫기") } else { ("닫기", "") };
        // A failed or cancelled update of an app still in the list can be retried elevated from here.
        let retry = matches!(h.outcome.as_str(), "failed" | "cancelled") && !self.busy && !self.scan_failed && self.list_row(&h.id, &h.source).is_some();
        let (id, source) = (h.id.clone(), h.source.clone());
        self.show_dialog("업데이트 상세", &body, primary, secondary, action);
        if retry {
            self.add_dialog_extra("관리자 권한으로 다시 시도", Box::new(move |a: &mut App| a.retry_as_admin(&id, &source)));
        }
    }

    /// The selectable list row for a package, if it is still offered.
    fn list_row(&self, id: &str, source: &str) -> Option<usize> {
        self.list.rows.iter().position(|r| r.package.id.eq_ignore_ascii_case(id) && r.package.source.eq_ignore_ascii_case(source) && r.can_select())
    }

    /// Selects only this app, remembers it as needing administrator rights and opens the review.
    fn retry_as_admin(&mut self, id: &str, source: &str) {
        if self.busy || self.checking {
            return;
        }
        let Some(i) = self.list_row(id, source) else {
            return;
        };
        if let Err(error) = self.backend.elevation_allowed().and_then(|()| self.elevated_target(&self.list.rows[i]).validate()) {
            let body = format!("{} · {error}", self.list.rows[i].package.name);
            self.list.rows[i].selected = false;
            self.render_list();
            self.show_dialog("관리자 권한으로 다시 시도할 수 없음", &body, "확인", "", None);
            return;
        }
        let p = self.list.rows[i].package.clone();
        let machine_wide = self.list.rows[i].machine_wide;
        self.set_admin(&p, machine_wide, true);
        for r in &mut self.list.rows {
            r.selected = false;
        }
        self.list.rows[i].selected = true;
        self.ui.global::<Updates>().set_query(s(""));
        self.ui.set_page(0);
        self.render_list();
        self.review();
    }

    fn export_name(&self) -> String {
        file_name_safe(&format!("Freshet-{}-{}.csv", platform::computer_name(), Local::now().format("%Y%m%d")))
    }

    fn export(&mut self, path: std::path::PathBuf) {
        match storage::export_csv(&path, &self.history) {
            Ok(()) => self.ui.set_status_text(s("CSV 이력을 저장했습니다.")),
            Err(e) => self.show_dialog("내보내기 오류", &e.to_string(), "확인", "", None),
        }
    }

    fn dialog_done(&mut self, ok: bool) {
        self.ui.global::<Dialog>().set_open(false);
        self.dialog_extra = None;
        if let Some(action) = self.dialog.take().filter(|_| ok) {
            action(self);
        }
    }

    fn dialog_extra(&mut self) {
        self.ui.global::<Dialog>().set_open(false);
        self.dialog = None;
        if let Some(action) = self.dialog_extra.take() {
            action(self);
        }
    }

    fn close_requested(&mut self) -> slint::CloseRequestResponse {
        if self.upgrading {
            self.show_dialog("설치 진행 중", "업데이트가 진행 중입니다. ‘현재 앱 완료 후 중지’를 누르고 설치가 끝나면 종료해 주세요.", "확인", "", None);
            return slint::CloseRequestResponse::KeepWindowShown;
        }
        self.lifetime.store(true, Ordering::Relaxed);
        self.cancel_metadata(false);
        platform::clear_notification(self.ui.window());
        slint::CloseRequestResponse::HideWindow
    }
}

fn connect(ui: &AppWindow) {
    let u = ui.global::<Updates>();
    u.on_toggle(|row| {
        with_app(|a| a.toggle(row));
    });
    u.on_row_action(|row, action| {
        with_app(|a| a.row_action(row, action));
    });
    u.on_select_failed(|| {
        with_app(|a| a.select_failed());
    });
    u.on_select_all(|| {
        with_app(|a| a.select_all());
    });
    u.on_search(|_| {
        with_app(|a| a.render_list());
    });
    u.on_refresh(|| {
        with_app(|a| a.scan(false));
    });
    u.on_upgrade(|| {
        with_app(|a| a.review());
    });
    u.on_stop(|| {
        with_app(|a| a.stop_queue());
    });
    u.on_dismiss_run(|| {
        with_app(|a| {
            if !a.upgrading {
                a.ui.global::<Updates>().set_run_visible(false);
            }
        });
    });
    u.on_open_installer(|| {
        with_app(|a| a.open(STORE));
    });
    u.on_open_winget_help(|| {
        with_app(|a| a.open(WINGET_HELP));
    });

    let h = ui.global::<History>();
    h.on_open(|i| {
        with_app(|a| a.history_detail(i));
    });
    h.on_search(|_| {
        with_app(|a| a.render_history());
    });
    let weak = ui.as_weak();
    h.on_export_csv(move || {
        // The save dialog runs its own message loop, so it is shown outside the controller.
        let (Some(ui), Some(name)) = (weak.upgrade(), with_app(|a| a.export_name())) else {
            return;
        };
        if let Some(path) = platform::save_file_dialog(ui.window(), &name) {
            with_app(|a| a.export(path));
        }
    });

    let hidden = ui.global::<Hidden>();
    hidden.on_restore(|i| {
        with_app(|a| a.restore(usize::try_from(i).ok()));
    });
    hidden.on_restore_all(|| {
        with_app(|a| a.restore(None));
    });

    let st = ui.global::<Settings>();
    st.on_changed(|kind, value| {
        with_app(|a| a.setting_changed(kind, value));
    });
    st.on_source_agreement(|| {
        with_app(|a| a.source_agreement());
    });
    st.on_open_data(|| {
        with_app(|a| {
            let root = a.storage.root().display().to_string();
            a.open(&root);
        });
    });
    st.on_clear_holds(|| {
        with_app(|a| a.clear_holds());
    });
    st.on_font_license(|| {
        with_app(|a| a.show_dialog("Pretendard · SIL Open Font License", include_str!("../../Freshet/Assets/Fonts/OFL.txt"), "닫기", "", None));
    });

    ui.global::<Dialog>().on_done(|ok| {
        with_app(|a| a.dialog_done(ok));
    });
    ui.global::<Dialog>().on_extra_clicked(|| {
        with_app(|a| a.dialog_extra());
    });
    ui.global::<Review>().on_done(|ok| {
        with_app(|a| a.review_done(ok));
    });
    st.on_theme_changed(|i| {
        with_app(|a| a.theme_changed(i));
    });
    st.on_self_updating_changed(|i| {
        with_app(|a| a.self_updating_changed(i));
    });
    let about = ui.global::<About>();
    about.on_install(|| {
        with_app(|a| a.self_update());
    });
    about.on_check_now(|| {
        with_app(|a| a.check_for_update(true));
    });
    about.on_release_notes(|| {
        with_app(|a| {
            let v = a.ui.global::<About>().get_new_version();
            a.open(&format!("https://github.com/BeepLabX/Freshet/releases/tag/v{v}"));
        });
    });
    ui.window().on_close_requested(|| with_app(|a| a.close_requested()).unwrap_or(slint::CloseRequestResponse::HideWindow));
}
