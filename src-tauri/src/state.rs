use disk_god_core::attribution::Attribution;
use disk_god_core::cleanup::CleanupPlan;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use disk_god_core::scan::Scan;
use disk_god_core::attribution::OwnerId;
use disk_god_core::usage::OwnerUsage;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

pub struct AppState {
    busy: AtomicBool,
    /// Scan and its attribution share one lock so they are always replaced together.
    pub scan: Mutex<Option<(Scan, Attribution)>>,
    /// Usage records of the current scan. Lock order: `scan` first, then `usage`.
    pub usage: Mutex<HashMap<OwnerId, OwnerUsage>>,
    pub startup_scan: Mutex<Option<String>>,
    /// "추천하지 않기" keys; read once at start, replaced only after a successful save.
    pub dismissed: Mutex<HashSet<String>>,
    /// False when dismissed.json existed but could not be read at start: never saved this run (fixed at load).
    pub dismissed_writable: bool,
    /// Same for settings.json (tour_done).
    pub settings_writable: bool,
    /// The one plan the user may still run, with its id. Cleared by a new scan; taken (so runs at most once) by `take_plan`.
    pub pending_plan: Mutex<Option<(u64, CleanupPlan)>>,
    pub plan_seq: AtomicU64,
    pub cancel: Arc<AtomicBool>,
    /// Item key -> bytes freed since the current scan; cleared by a new scan.
    pub cleaned: Mutex<HashMap<String, u64>>,
    /// Which of cleanup/uninstall/restore is running (R5); at most one, and never during a scan.
    op: Mutex<Option<&'static str>>,
    /// Polled by the running uninstaller wait; set by `stop_waiting`.
    pub stop_waiting: Arc<AtomicBool>,
    /// Install dir / uninstall key of the last uninstall run (the owner may vanish after a rescan).
    pub last_uninstall: Mutex<Option<LastUninstall>>,
}

#[derive(Clone, Debug)]
pub struct LastUninstall {
    pub key: String,
    pub install_dir: Option<std::path::PathBuf>,
    pub uninstall_key: Option<String>,
}

pub const OP_BUSY: &str = "다른 작업이 진행 중입니다";

impl Default for AppState {
    fn default() -> Self {
        Self::load_from(crate::settings::dismissed_path().as_deref(), crate::settings::settings_path().as_deref())
    }
}

pub const DISMISS_NOT_SAVED: &str = "설정 파일을 읽지 못해 이번에는 '추천하지 않기'를 저장하지 않습니다. 앱을 다시 켜면 이전 목록이 그대로 있습니다.";

impl AppState {
    /// Reads both settings files once; the writable flags stay as found for the whole run.
    pub fn load_from(dismissed_path: Option<&std::path::Path>, settings_path: Option<&std::path::Path>) -> Self {
        use crate::settings::Loaded;
        let loaded = dismissed_path.map(crate::settings::load);
        let dismissed_writable = loaded.as_ref().is_none_or(|l| l.writable());
        let dismissed = match loaded { Some(Loaded::Ok(s)) => s, _ => HashSet::new() };
        let settings_writable = settings_path.map(crate::settings::load_tour_done).is_none_or(|l| l.writable());
        Self { dismissed_writable, settings_writable, busy: AtomicBool::default(), scan: Mutex::default(), usage: Mutex::default(), startup_scan: Mutex::default(), dismissed: Mutex::new(dismissed), pending_plan: Mutex::default(), plan_seq: AtomicU64::new(0), cancel: Arc::default(), cleaned: Mutex::default(), op: Mutex::default(), stop_waiting: Arc::default(), last_uninstall: Mutex::default() }
    }

    /// Updates the in-memory set; writes `path` only when the file was readable at start.
    /// Ok(Some(notice)) = applied but not saved (the caller shows the notice).
    pub fn set_dismissed_at(&self, path: &std::path::Path, key: String, dismissed: bool) -> Result<Option<String>, String> {
        let mut guard = self.dismissed.lock().unwrap();
        let mut next = guard.clone();
        if dismissed { next.insert(key) } else { next.remove(&key) };
        if !self.dismissed_writable {
            *guard = next;
            return Ok(Some(DISMISS_NOT_SAVED.into()));
        }
        crate::settings::save(path, &next).map_err(|e| format!("저장하지 못했습니다: {e}"))?;
        *guard = next;
        Ok(None)
    }

    /// Silent no-op when settings.json could not be read at start.
    pub fn set_tour_done_at(&self, path: &std::path::Path, done: bool) -> std::io::Result<()> {
        if !self.settings_writable {
            return Ok(());
        }
        crate::settings::save_tour_done(path, done)
    }
}

/// Clears the busy flag on drop, so it is released on every exit path (incl. scan errors).
#[derive(Debug)]
pub struct ScanGuard<'a>(&'a AtomicBool);

impl Drop for ScanGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Releases the op lock on drop.
#[derive(Debug)]
pub struct OpGuard<'a>(&'a Mutex<Option<&'static str>>);

impl Drop for OpGuard<'_> {
    fn drop(&mut self) {
        *self.0.lock().unwrap() = None;
    }
}

impl AppState {
    pub fn try_begin(&self) -> Result<ScanGuard<'_>, &'static str> {
        if self.busy.swap(true, Ordering::AcqRel) {
            return Err("이미 스캔 중입니다");
        }
        // a cleanup/uninstall/restore is running: scanning would replace the scan under it
        if self.op.lock().unwrap().is_some() {
            self.busy.store(false, Ordering::Release);
            return Err(OP_BUSY);
        }
        Ok(ScanGuard(&self.busy))
    }

    /// Cleanup, uninstall and restore exclude each other and scans.
    pub fn begin_op(&self, name: &'static str) -> Result<OpGuard<'_>, &'static str> {
        let mut g = self.op.lock().unwrap();
        if g.is_some() || self.busy.load(Ordering::Acquire) {
            return Err(OP_BUSY);
        }
        *g = Some(name);
        Ok(OpGuard(&self.op))
    }

    /// Why a preview must not offer to run right now.
    pub fn busy_reason(&self) -> Option<&'static str> {
        (self.op.lock().unwrap().is_some() || self.busy.load(Ordering::Acquire)).then_some(OP_BUSY)
    }

    /// Removes and returns the pending plan only when its id is `id`; otherwise leaves it alone.
    pub fn take_plan(&self, id: u64) -> Result<CleanupPlan, &'static str> {
        let mut g = self.pending_plan.lock().unwrap();
        if g.as_ref().is_some_and(|(p, _)| *p == id) {
            return Ok(g.take().unwrap().1);
        }
        Err("계획이 바뀌었습니다. 다시 시도해 주세요")
    }

    /// A new scan invalidates the plan and the cleaned marks.
    pub fn reset_cleanup(&self) {
        *self.pending_plan.lock().unwrap() = None;
        self.cleaned.lock().unwrap().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use disk_god_core::cleanup::{plan, CleanupContext};
    use disk_god_core::scan;
    use std::os::windows::fs::OpenOptionsExt;

    fn lock(p: &std::path::Path) -> std::fs::File {
        std::fs::OpenOptions::new().read(true).share_mode(0).open(p).unwrap()
    }

    #[test]
    fn unreadable_file_is_not_overwritten() {
        let d = std::env::temp_dir().join(format!("dg-a3-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let (dp, sp) = (d.join("dismissed.json"), d.join("settings.json"));
        let (dbytes, sbytes) = (br#"{"version":1,"dismissed":["old"]}"#, br#"{"version":1,"tour_done":true}"#);
        std::fs::write(&dp, dbytes).unwrap();
        std::fs::write(&sp, sbytes).unwrap();
        let (l1, l2) = (lock(&dp), lock(&sp));
        assert_eq!(crate::settings::load(&dp), crate::settings::Loaded::Unreadable);
        assert_eq!(crate::settings::load_tour_done(&sp), crate::settings::Loaded::Unreadable);
        let st = AppState::load_from(Some(&dp), Some(&sp));
        assert!(!st.dismissed_writable && !st.settings_writable);
        // dismiss: in-memory change + notice, no write
        let r = st.set_dismissed_at(&dp, "new".into(), true).unwrap();
        assert_eq!(r.as_deref(), Some(DISMISS_NOT_SAVED));
        assert!(st.dismissed.lock().unwrap().contains("new"));
        st.set_tour_done_at(&sp, false).unwrap();
        drop((l1, l2));
        // unlocked later in the same run: state is fixed at load, still no save
        st.set_dismissed_at(&dp, "again".into(), true).unwrap();
        st.set_tour_done_at(&sp, false).unwrap();
        assert_eq!(std::fs::read(&dp).unwrap(), dbytes);
        assert_eq!(std::fs::read(&sp).unwrap(), sbytes);
        assert!(!d.join("dismissed.json.tmp").exists() && !d.join("settings.json.tmp").exists());
        // next launch loads the original list
        let st2 = AppState::load_from(Some(&dp), Some(&sp));
        assert!(st2.dismissed_writable && st2.settings_writable);
        assert_eq!(*st2.dismissed.lock().unwrap(), std::collections::HashSet::from(["old".to_string()]));
        // readable file still saves normally
        assert_eq!(st2.set_dismissed_at(&dp, "x".into(), true).unwrap(), None);
        assert!(std::fs::read_to_string(&dp).unwrap().contains("\"x\""));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn run_requires_matching_plan_id() {
        // Empty plan over a tempdir scan; nothing here ever executes.
        let d = std::env::temp_dir().join(format!("dg-t4-plan-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let s = scan::scan(&d, &|_| {}).unwrap();
        let ctx = CleanupContext { volume_root: d.clone(), current_profile: d.clone(), all_profiles: vec![], onedrive_roots: vec![], documents: None, saved_games: None };
        let p = plan(&s, &Attribution { owners: vec![], unclassified: 0, unlinked: 0, unclassified_items: vec![] }, &[], &ctx);
        let _ = std::fs::remove_dir_all(&d);
        let st = AppState::default();
        assert_eq!(st.take_plan(1).unwrap_err(), "계획이 바뀌었습니다. 다시 시도해 주세요"); // none pending
        *st.pending_plan.lock().unwrap() = Some((5, p));
        assert!(st.take_plan(4).is_err());
        assert!(st.pending_plan.lock().unwrap().is_some(), "mismatch keeps the plan");
        assert!(st.take_plan(5).is_ok());
        assert!(st.take_plan(5).is_err(), "runs at most once");
    }

    #[test]
    fn second_scan_rejected_while_busy() {
        let s = AppState::default();
        let g = s.try_begin().unwrap();
        assert_eq!(s.try_begin().unwrap_err(), "이미 스캔 중입니다");
        drop(g);
        assert!(s.try_begin().is_ok());
    }

    #[test]
    fn ops_exclude_each_other_and_scans() {
        let s = AppState::default();
        let g = s.begin_op("cleanup").unwrap();
        assert_eq!(s.begin_op("uninstall").unwrap_err(), OP_BUSY);
        assert_eq!(s.try_begin().unwrap_err(), OP_BUSY);
        assert!(s.busy_reason().is_some());
        drop(g);
        assert!(s.busy_reason().is_none());
        let sg = s.try_begin().unwrap();
        assert_eq!(s.begin_op("restore").unwrap_err(), OP_BUSY);
        assert!(s.busy_reason().is_some());
        drop(sg);
        assert!(s.begin_op("restore").is_ok());
    }
}
