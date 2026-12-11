//! The updates list and the update queue, without any UI. Port of the list
//! logic in 1.x `MainWindow`: holds, hiding, filtering, the header checkbox,
//! carrying the last outcome over a rescan, and the queue summary.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::elevation::Target;
use crate::engine::{self, Attempt, Commands, Elevation, ElevationCancelled, Hooks};
use crate::model::{HiddenPackage, HistoryEntry, InstallChoice, Package, Preferences, SkippedVersion, Tone};
use crate::sizes::{self, SizeState};
use crate::storage::Storage;
use crate::table::same_name;

pub const SIZE_PENDING_NOTE: &str = "설치 파일의 예상 용량을 조회합니다. 추가 다운로드와 의존 패키지는 포함되지 않을 수 있습니다.";

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub package: Package,
    /// Position in winget's output; the list keeps that order.
    pub order: usize,
    pub selected: bool,
    pub hidden: bool,
    pub excluded: bool,
    /// The user skipped this available version.
    pub skipped: bool,
    pub status: String,
    pub tone: Tone,
    pub size: SizeState,
    pub size_note: String,
    /// Installed for all users, so it updates only with administrator rights.
    pub machine_wide: bool,
}

impl Row {
    pub fn can_select(&self) -> bool {
        !self.excluded && !self.hidden && !self.skipped
    }

    /// Held and skipped rows sit at the end and can't be selected.
    pub fn set_aside(&self) -> bool {
        self.excluded || self.skipped
    }

    pub fn set_status(&mut self, text: &str, tone: Tone) {
        self.status = text.into();
        self.tone = tone;
    }

    pub fn set_outcome(&mut self, h: &HistoryEntry) {
        self.set_status(&h.outcome_line(), h.tone());
    }

    fn set_held(&mut self, held: bool) {
        self.excluded = held;
        self.show_state();
    }

    fn set_skipped(&mut self, skipped: bool) {
        self.skipped = skipped;
        self.show_state();
    }

    fn show_state(&mut self) {
        if self.set_aside() {
            self.selected = false;
        }
        if self.excluded {
            self.set_status("보류됨", Tone::Muted);
        } else if self.skipped {
            let text = format!("{} 건너뜀", self.package.available);
            self.set_status(&text, Tone::Muted);
        } else {
            self.set_status("업데이트 가능", Tone::Success);
        }
    }

    pub fn size_text(&self) -> String {
        match self.size {
            SizeState::Known(b) => format!("약 {}", sizes::format_bytes(b)),
            SizeState::Pending => "조회 중…".into(),
            SizeState::Unavailable => "확인 불가".into(),
        }
    }
}

fn held(prefs: &Preferences, p: &Package) -> bool {
    let key = p.hold_key();
    prefs.excluded_ids.iter().any(|k| same_name(k, &key))
}

fn is_hidden(prefs: &Preferences, p: &Package) -> bool {
    prefs.hidden_packages.iter().any(|h| h.matches(p))
}

/// Changes preferences, saves them, and puts them back if the save fails.
fn save_or_restore(prefs: &mut Preferences, save: &mut dyn FnMut(&Preferences) -> io::Result<()>, change: impl FnOnce(&mut Preferences)) -> io::Result<()> {
    let previous = prefs.clone();
    change(prefs);
    save(prefs).inspect_err(|_| *prefs = previous)
}

#[derive(Debug, Default)]
pub struct UpdateList {
    pub rows: Vec<Row>,
}

impl UpdateList {
    /// The rows for a fresh scan. A package whose last attempt at this very
    /// version change did not succeed shows that outcome again.
    pub fn from_scan(packages: Vec<Package>, prefs: &Preferences, history: &[HistoryEntry]) -> Self {
        let rows = packages
            .into_iter()
            .enumerate()
            .map(|(order, package)| {
                let mut row = Row { hidden: is_hidden(prefs, &package), excluded: false, skipped: prefs.is_skipped(&package), selected: false, order, status: String::new(), tone: Tone::Success, size: SizeState::Pending, size_note: SIZE_PENDING_NOTE.into(), machine_wide: false, package };
                row.set_held(held(prefs, &row.package));
                if !row.set_aside() {
                    // History is newest first; only the latest attempt for this package counts.
                    let p = &row.package;
                    if let Some(last) = history.iter().find(|h| same_name(&h.id, &p.id) && same_name(&h.source, &p.source))
                        && last.before == p.installed
                        && last.target == p.available
                        && last.outcome != "success"
                    {
                        row.set_outcome(last);
                    }
                }
                row
            })
            .collect();
        Self { rows }
    }

    /// Marks the rows whose `source/id` is in `keys` as installed for all users.
    pub fn mark_machine_wide(&mut self, keys: &[String]) {
        for r in &mut self.rows {
            let key = r.package.hold_key();
            r.machine_wide = keys.iter().any(|k| same_name(k, &key));
        }
    }

    /// Rows on screen for a search, in display order: held rows last.
    pub fn visible(&self, query: &str) -> Vec<usize> {
        let query = query.to_lowercase();
        let mut shown: Vec<usize> = (0..self.rows.len())
            .filter(|&i| {
                let r = &self.rows[i];
                !r.hidden && (query.is_empty() || r.package.name.to_lowercase().contains(&query) || r.package.id.to_lowercase().contains(&query))
            })
            .collect();
        shown.sort_by_key(|&i| (self.rows[i].set_aside(), self.rows[i].order));
        shown
    }

    /// The header checkbox over the visible selectable rows: `None` is partial.
    pub fn header(&self, query: &str) -> Option<bool> {
        let selectable: Vec<_> = self.visible(query).into_iter().map(|i| &self.rows[i]).filter(|r| r.can_select()).collect();
        if selectable.is_empty() || selectable.iter().all(|r| !r.selected) {
            Some(false)
        } else if selectable.iter().all(|r| r.selected) {
            Some(true)
        } else {
            None
        }
    }

    /// Selects every visible selectable row, or clears them if all were selected.
    pub fn toggle_all(&mut self, query: &str) {
        let targets: Vec<usize> = self.visible(query).into_iter().filter(|&i| self.rows[i].can_select()).collect();
        let select = targets.iter().any(|&i| !self.rows[i].selected);
        for i in targets {
            self.rows[i].selected = select;
        }
    }

    pub fn select(&mut self, i: usize, selected: bool) {
        if let Some(r) = self.rows.get_mut(i) {
            r.selected = selected && r.can_select();
        }
    }

    pub fn selected(&self) -> Vec<usize> {
        (0..self.rows.len()).filter(|&i| self.rows[i].selected && self.rows[i].can_select()).collect()
    }

    pub fn available_count(&self) -> usize {
        self.rows.iter().filter(|r| !r.hidden).count()
    }

    /// The footer line: estimated download for the selected rows.
    pub fn size_summary(&self) -> String {
        sizes::summary(self.selected().into_iter().map(|i| self.rows[i].size))
    }

    pub fn toggle_hold(&mut self, i: usize, prefs: &mut Preferences, save: &mut dyn FnMut(&Preferences) -> io::Result<()>) -> io::Result<()> {
        let row = &self.rows[i];
        let key = row.package.hold_key();
        let hold = !row.excluded;
        save_or_restore(prefs, save, |p| {
            p.excluded_ids.retain(|k| !same_name(k, &key));
            if hold {
                p.excluded_ids.push(key.clone());
            }
        })?;
        self.rows[i].set_held(hold);
        Ok(())
    }

    /// Skips this row's available version, or takes the skip back.
    pub fn toggle_skip(&mut self, i: usize, prefs: &mut Preferences, save: &mut dyn FnMut(&Preferences) -> io::Result<()>) -> io::Result<()> {
        let row = &self.rows[i];
        let key = row.package.hold_key();
        let version = row.package.available.clone();
        let skip = !row.skipped;
        save_or_restore(prefs, save, |p| {
            p.skipped_versions.retain(|s| !same_name(&s.key, &key));
            if skip {
                p.skipped_versions.push(SkippedVersion { key: key.clone(), version });
            }
        })?;
        self.rows[i].set_skipped(skip);
        Ok(())
    }

    /// The visible rows whose last attempt failed and can be selected again.
    /// `only` limits them to these package IDs, such as the ones the last run tried.
    fn failed(&self, query: &str, only: Option<&[String]>) -> Vec<usize> {
        self.visible(query)
            .into_iter()
            .filter(|&i| {
                let r = &self.rows[i];
                r.tone == Tone::Danger && r.can_select() && only.is_none_or(|ids| ids.iter().any(|id| same_name(id, &r.package.id)))
            })
            .collect()
    }

    /// Selects the failed rows, so they can be tried again.
    pub fn select_failed(&mut self, query: &str, only: Option<&[String]>) -> usize {
        let failed = self.failed(query, only);
        for &i in &failed {
            self.rows[i].selected = true;
        }
        failed.len()
    }

    pub fn failed_count(&self, query: &str, only: Option<&[String]>) -> usize {
        self.failed(query, only).len()
    }

    /// Saves a per-app installer choice: `None` follows the global setting.
    pub fn set_install_choice(&self, i: usize, mode: Option<&str>, prefs: &mut Preferences, save: &mut dyn FnMut(&Preferences) -> io::Result<()>) -> io::Result<()> {
        let key = self.rows[i].package.hold_key();
        save_or_restore(prefs, save, |p| {
            p.install_modes.retain(|c| !same_name(&c.key, &key));
            if let Some(m) = mode {
                p.install_modes.push(InstallChoice { key: key.clone(), mode: m.into() });
            }
        })
    }

    pub fn hide(&mut self, i: usize, prefs: &mut Preferences, save: &mut dyn FnMut(&Preferences) -> io::Result<()>) -> io::Result<()> {
        if self.rows[i].hidden {
            return Ok(());
        }
        let p = &self.rows[i].package;
        let entry = HiddenPackage { name: p.name.clone(), id: p.id.clone(), source: p.source.clone() };
        save_or_restore(prefs, save, |p| p.hidden_packages.push(entry))?;
        let row = &mut self.rows[i];
        row.hidden = true;
        row.selected = false;
        Ok(())
    }

    /// Unhides entries, including ones the current scan does not list. A
    /// restored row keeps its hold and stays unselected.
    pub fn restore_hidden(&mut self, entries: &[HiddenPackage], prefs: &mut Preferences, save: &mut dyn FnMut(&Preferences) -> io::Result<()>) -> io::Result<()> {
        save_or_restore(prefs, save, |p| {
            for e in entries {
                if let Some(at) = p.hidden_packages.iter().position(|h| h == e) {
                    p.hidden_packages.remove(at);
                }
            }
        })?;
        for r in &mut self.rows {
            r.hidden = is_hidden(prefs, &r.package);
            if r.hidden {
                r.selected = false;
            }
        }
        Ok(())
    }

    /// Takes the hidden state of every row from `prefs` after they changed elsewhere.
    pub fn sync_hidden(&mut self, prefs: &Preferences) {
        for r in &mut self.rows {
            r.hidden = is_hidden(prefs, &r.package);
            if r.hidden {
                r.selected = false;
            }
        }
    }

    pub fn clear_holds(&mut self, prefs: &mut Preferences, save: &mut dyn FnMut(&Preferences) -> io::Result<()>) -> io::Result<()> {
        save_or_restore(prefs, save, |p| p.excluded_ids.clear())?;
        for r in &mut self.rows {
            r.set_held(false);
        }
        Ok(())
    }
}

/// Counts for the result line under the queue.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    pub total: usize,
    pub done: usize,
    pub succeeded: usize,
    pub restart: usize,
    pub needs_check: usize,
    pub failed: usize,
    pub cancelled: usize,
}

impl Tally {
    fn record(&mut self, outcome: &str) {
        self.done += 1;
        match outcome {
            "success" => self.succeeded += 1,
            "failed" => self.failed += 1,
            "app-restart" => self.restart += 1,
            "cancelled" => self.cancelled += 1,
            _ => self.needs_check += 1,
        }
    }

    pub fn summary(&self) -> String {
        let mut s = format!("완료 {}개 · 앱 재시작 필요 {}개 · 적용 확인 필요 {}개 · 실패 {}개", self.succeeded, self.restart, self.needs_check, self.failed);
        if self.cancelled > 0 {
            s.push_str(&format!(" · 취소 {}개", self.cancelled));
        }
        if self.done < self.total {
            s.push_str(&format!(" · 미실행 {}개", self.total - self.done));
        }
        s
    }
}

pub enum QueueEvent<'a> {
    AwaitingElevation,
    /// The package at this queue position is about to run.
    Next(usize),
    Started(&'a HistoryEntry),
    Progress(&'a str),
    Verifying,
    Finished(usize, &'a HistoryEntry),
}

/// Runs the queue one package at a time. `stop` ends it after the current
/// package; an installer that has started is never interrupted. An error
/// writing history stops the queue and is returned with the tally.
pub fn run_queue(storage: &Storage, commands: &dyn Commands, queue: &[Package], attempt: &dyn Fn(&Package) -> Attempt, stop: &AtomicBool, delay: &dyn Fn(), events: &mut dyn FnMut(QueueEvent)) -> (Tally, Option<String>) {
    let mut tally = Tally { total: queue.len(), ..Default::default() };
    let mut targets = Vec::new();
    let attempts: Vec<_> = queue.iter().map(|p| {
        let attempt = attempt(p);
        let target_index = attempt.elevated.then(|| {
            let target = Target::new(p, &attempt);
            target.validate()?;
            let index = targets.len();
            targets.push(target);
            Ok(index)
        });
        (attempt, target_index)
    }).collect();
    let mut approval = if targets.is_empty() || stop.load(Ordering::Relaxed) {
        Ok(None)
    } else {
        events(QueueEvent::AwaitingElevation);
        commands.start_elevated_batch(&targets)
    };
    let declined = approval.as_ref().is_err_and(|e| e.is::<ElevationCancelled>());
    for (i, (p, (attempt, target_index))) in queue.iter().zip(&attempts).enumerate() {
        if stop.load(Ordering::Relaxed) {
            if !declined {
                break;
            }
            if !attempt.elevated {
                continue;
            }
        }
        let elevation = match (target_index, &mut approval) {
            (Some(_), Err(error)) if declined => Elevation::Rejected(error),
            (Some(Err(error)), _) => Elevation::Rejected(error),
            (Some(Ok(_)), Err(error)) => Elevation::Rejected(error),
            (Some(Ok(index)), Ok(Some(batch))) => Elevation::Batch(batch.as_mut(), *index),
            (None, Ok(Some(batch))) => {
                batch.keep_alive();
                Elevation::Simulate
            }
            _ => Elevation::Simulate,
        };
        events(QueueEvent::Next(i));
        let events = std::cell::RefCell::new(&mut *events);
        let result = engine::execute_item(storage, commands, p, attempt, elevation, Hooks {
            started: &mut |h| (events.borrow_mut())(QueueEvent::Started(h)),
            progress: &mut |t| (events.borrow_mut())(QueueEvent::Progress(t)),
            verifying: &mut || (events.borrow_mut())(QueueEvent::Verifying),
            delay,
        });
        match result {
            Ok(entry) => {
                tally.record(&entry.outcome);
                (events.borrow_mut())(QueueEvent::Finished(i, &entry));
            }
            Err(e) => {
                return (tally, Some(format!("기록 저장 또는 실행 오류로 대기열을 중지했습니다: {e}")));
            }
        }
    }
    (tally, None)
}
