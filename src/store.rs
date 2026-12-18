//! Backup jobs, settings file and per-job status, shared by the GUI and the
//! headless `--run` mode the scheduled tasks use.
//!
//! %APPDATA%\Robo-Backup\jobs.json          the jobs
//! %APPDATA%\Robo-Backup\state\<id>.json    result of the last run
//! %APPDATA%\Robo-Backup\logs\<id>.log      run log (trimmed)

use crate::robo::RoboOpts;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Method {
    Zip,
    Mirror,
    Copy,
    /// Whole-drive system image with Windows' own wbadmin. Needs admin.
    Image,
}

impl Method {
    pub fn label(self) -> &'static str {
        match self {
            Method::Zip => "Dated zip copies",
            Method::Mirror => "Mirror (exact copy)",
            Method::Copy => "Copy, never delete",
            Method::Image => "Full drive image (Windows Backup)",
        }
    }
}

/// "C:", "c:\", "C:\something" -> Some("C:"). Anything else -> None.
pub fn drive_of(s: &str) -> Option<String> {
    let s = s.trim();
    let b = s.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        Some(format!("{}:", (b[0] as char).to_ascii_uppercase()))
    } else {
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Repeat {
    Daily,
    Weekly(Weekday),
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Weekday {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

impl Weekday {
    pub const ALL: [Weekday; 7] = [
        Weekday::Monday,
        Weekday::Tuesday,
        Weekday::Wednesday,
        Weekday::Thursday,
        Weekday::Friday,
        Weekday::Saturday,
        Weekday::Sunday,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Weekday::Monday => "Monday",
            Weekday::Tuesday => "Tuesday",
            Weekday::Wednesday => "Wednesday",
            Weekday::Thursday => "Thursday",
            Weekday::Friday => "Friday",
            Weekday::Saturday => "Saturday",
            Weekday::Sunday => "Sunday",
        }
    }
    pub fn to_chrono(self) -> chrono::Weekday {
        use chrono::Weekday as W;
        match self {
            Weekday::Monday => W::Mon,
            Weekday::Tuesday => W::Tue,
            Weekday::Wednesday => W::Wed,
            Weekday::Thursday => W::Thu,
            Weekday::Friday => W::Fri,
            Weekday::Saturday => W::Sat,
            Weekday::Sunday => W::Sun,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Schedule {
    pub enabled: bool,
    pub time: String,
    pub repeat: Repeat,
    /// When automatic backup was last switched on (for missed-run checks).
    pub enabled_at: String,
}

impl Default for Schedule {
    fn default() -> Self {
        Self { enabled: false, time: "04:00".into(), repeat: Repeat::Daily, enabled_at: String::new() }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Job {
    pub id: String,
    pub name: String,
    pub source: String,
    pub dest: String,
    pub method: Method,
    /// Zip file names: <prefix>_YYYY-MM-DD_HHMM.zip. Fixed at creation so
    /// renaming the job doesn't orphan old backups.
    pub prefix: String,
    pub keep_daily: u32,
    pub keep_weekly: u32,
    /// Image method: how much of the backup drive older image versions may
    /// use, in percent. When it's full, Windows deletes the oldest first.
    pub image_space_pct: u32,
    pub exclude_files: String,
    pub exclude_dirs: String,
    pub robo: RoboOpts,
    pub schedule: Schedule,
    /// Name of the Task Scheduler task currently registered for this job.
    pub task_name: String,
}

impl Default for Job {
    fn default() -> Self {
        Self {
            id: new_id(),
            name: "New backup".into(),
            source: String::new(),
            dest: String::new(),
            method: Method::Zip,
            prefix: "Backup".into(),
            keep_daily: 7,
            keep_weekly: 4,
            image_space_pct: 50,
            exclude_files: String::new(),
            exclude_dirs: String::new(),
            robo: RoboOpts::default(),
            schedule: Schedule::default(),
            task_name: String::new(),
        }
    }
}

impl Job {
    pub fn is_complete(&self) -> bool {
        !self.source.trim().is_empty() && !self.dest.trim().is_empty()
    }

    /// Problems that stop a run, in plain words.
    pub fn problem(&self) -> Option<String> {
        if self.method == Method::Image {
            let (Some(s), Some(d)) = (drive_of(&self.source), drive_of(&self.dest)) else {
                return Some(if drive_of(&self.source).is_none() {
                    "A drive image needs a drive to back up, like C:".into()
                } else {
                    "A drive image needs a backup drive, like H:".into()
                });
            };
            if s == d {
                return Some("The image can't be saved on the drive it's backing up".into());
            }
            return None;
        }
        let s = self.source.trim().trim_end_matches(['\\', '/']).to_lowercase();
        let d = self.dest.trim().trim_end_matches(['\\', '/']).to_lowercase();
        if s.is_empty() {
            return Some("Choose a folder to back up".into());
        }
        if d.is_empty() {
            return Some("Choose where to save the backup".into());
        }
        if s == d {
            return Some("The backup can't go into the folder it's backing up".into());
        }
        if d.starts_with(&format!("{s}\\")) || d.starts_with(&format!("{s}/")) {
            return Some("The backup location is inside the folder being backed up. Pick a folder outside it.".into());
        }
        None
    }
}

pub fn new_id() -> String {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{:08x}", (n ^ (n >> 32)) as u32)
}

/// Turn a job name into something safe for file and task names.
pub fn sanitize(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let s = s.trim_matches('_').to_string();
    if s.is_empty() {
        "Backup".into()
    } else {
        s
    }
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
#[serde(default)]
pub struct Config {
    pub jobs: Vec<Job>,
    pub selected: Option<String>,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(default)]
pub struct RunRecord {
    /// Local time the run finished, "YYYY-MM-DD HH:MM:SS".
    pub finished: String,
    /// true = started by Task Scheduler, false = "Back up now".
    pub scheduled: bool,
    pub ok: bool,
    pub warnings: u32,
    pub message: String,
    pub size: u64,
}

impl RunRecord {
    pub fn finished_time(&self) -> Option<chrono::NaiveDateTime> {
        chrono::NaiveDateTime::parse_from_str(&self.finished, "%Y-%m-%d %H:%M:%S").ok()
    }
}

/// Run history of one job, newest first.
#[derive(Clone, Serialize, Deserialize, Debug, Default)]
#[serde(default)]
pub struct State {
    pub history: Vec<RunRecord>,
}

impl State {
    pub const MAX_HISTORY: usize = 50;
    pub fn last(&self) -> Option<&RunRecord> {
        self.history.first()
    }
    pub fn last_scheduled(&self) -> Option<&RunRecord> {
        self.history.iter().find(|r| r.scheduled)
    }
    pub fn push(&mut self, r: RunRecord) {
        self.history.insert(0, r);
        self.history.truncate(Self::MAX_HISTORY);
    }
}

// ---------------------------------------------------------------------------

/// Folder name from before the app was renamed (RoboGUI, up to v0.3.3).
const OLD_DIR: &str = "RoboGUI";
const DIR: &str = "Robo-Backup";

fn data_base() -> PathBuf {
    // Scheduled tasks running while logged out may lack APPDATA.
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("AppData").join("Roaming")))
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn app_dir() -> PathBuf {
    let base = data_base();
    let (new, old) = (base.join(DIR), base.join(OLD_DIR));
    // Only if `migrate_old_data` failed: keep using the old folder rather
    // than start with no jobs.
    if !new.exists() && old.join("jobs.json").is_file() {
        old
    } else {
        new
    }
}

/// First start after the rename: copy jobs, history and logs from the RoboGUI
/// folder. The old folder is left alone, so tasks that still start the old
/// exe keep working until they are fixed.
pub fn migrate_old_data() {
    let base = data_base();
    let _ = migrate(&base.join(OLD_DIR), &base.join(DIR));
}

fn migrate(old: &Path, new: &Path) -> std::io::Result<()> {
    if new.exists() || !old.join("jobs.json").is_file() {
        return Ok(());
    }
    // Copy next to the target and rename, so a half-made copy is never used.
    let tmp = new.with_file_name(format!("{DIR}.migrating-{}", std::process::id()));
    let r = copy_data(old, &tmp).and_then(|_| std::fs::rename(&tmp, new));
    if r.is_err() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    r
}

fn copy_data(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let p = e?.path();
        let dest = to.join(p.file_name().unwrap());
        if p.is_dir() {
            copy_data(&p, &dest)?;
        } else if !matches!(p.extension().and_then(|x| x.to_str()), Some("lock" | "progress" | "tmp")) {
            // Locks and progress belong to a run of the old app.
            std::fs::copy(&p, &dest)?;
        }
    }
    Ok(())
}

fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)
}

pub fn load_config() -> Config {
    std::fs::read_to_string(app_dir().join("jobs.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .map(repair_times)
        .unwrap_or_default()
}

/// Up to v0.6.0 any text could be saved as the time, and Windows was then
/// given 04:00. Show the time those tasks really run at.
fn repair_times(mut c: Config) -> Config {
    for j in &mut c.jobs {
        j.schedule.time = crate::sched::parse_time(&j.schedule.time).unwrap_or_else(|| "04:00".into());
    }
    c
}

pub fn save_config(c: &Config) -> std::io::Result<()> {
    let s = serde_json::to_string_pretty(c).map_err(std::io::Error::other)?;
    write_atomic(&app_dir().join("jobs.json"), s.as_bytes())
}

pub fn load_state(id: &str) -> State {
    std::fs::read_to_string(app_dir().join("state").join(format!("{id}.json")))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Add a run to the job's history (re-reads first, so concurrent writers
/// don't drop each other's entries).
pub fn record_run(id: &str, r: RunRecord) {
    let mut s = load_state(id);
    s.push(r);
    save_state(id, &s);
}

pub fn save_state(id: &str, s: &State) {
    if let Ok(j) = serde_json::to_string_pretty(s) {
        let _ = write_atomic(&app_dir().join("state").join(format!("{id}.json")), j.as_bytes());
    }
}

pub fn log_path(id: &str) -> PathBuf {
    app_dir().join("logs").join(format!("{id}.log"))
}

pub fn append_log(id: &str, lines: &[String]) {
    use std::io::Write;
    let p = log_path(id);
    let _ = std::fs::create_dir_all(p.parent().unwrap());
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        for l in lines {
            let _ = writeln!(f, "{l}");
        }
    }
    // Keep the last 2000 lines.
    if std::fs::metadata(&p).map(|m| m.len() > 400_000).unwrap_or(false) {
        if let Ok(s) = std::fs::read_to_string(&p) {
            let v: Vec<&str> = s.lines().collect();
            let keep = v[v.len().saturating_sub(2000)..].join("\n");
            let _ = std::fs::write(&p, keep + "\n");
        }
    }
}

pub fn log_tail(id: &str, n: usize) -> Vec<String> {
    std::fs::read_to_string(log_path(id))
        .map(|s| {
            let v: Vec<String> = s.lines().map(String::from).collect();
            v[v.len().saturating_sub(n)..].to_vec()
        })
        .unwrap_or_default()
}

/// Live progress of a run, written by whichever process runs the job, so the
/// window can show a backup that Task Scheduler started in the background.
pub fn progress_path(id: &str) -> PathBuf {
    app_dir().join("state").join(format!("{id}.progress"))
}

pub fn write_progress(id: &str, text: &str) {
    let _ = write_atomic(&progress_path(id), text.as_bytes());
}

pub fn clear_progress(id: &str) {
    let _ = std::fs::remove_file(progress_path(id));
}

/// The progress text of a run that is going on right now in another process,
/// if any.
pub fn background_progress(id: &str) -> Option<String> {
    let lock = read_lock(&lock_path(id))?;
    if !lock.alive {
        return None;
    }
    let p = progress_path(id);
    if lock.pid.is_none() {
        // A lock from before 0.7 says nothing about its process: a live run
        // keeps refreshing the progress file, a crashed one doesn't.
        let fresh = std::fs::metadata(&p).ok()?.modified().ok()?.elapsed().ok()?;
        if fresh.as_secs() > 3600 {
            return None;
        }
    }
    let text = std::fs::read_to_string(p).unwrap_or_default();
    Some(if text.trim_matches(['\0', ' ']).is_empty() { "Starting…".into() } else { text })
}

/// Image versions found on the backup drive after the last image run
/// (listing them needs admin, so the elevated run saves them for the window).
#[derive(Clone, Serialize, Deserialize, Debug, Default)]
#[serde(default)]
pub struct ImageVersions {
    /// When the list was read, "YYYY-MM-DD HH:MM:SS" local time.
    pub checked: String,
    /// Backup times, local "YYYY-MM-DD HH:MM", newest first.
    pub versions: Vec<String>,
    /// Size of the newest image, in bytes (0 = not recorded yet).
    pub image_bytes: u64,
    /// Space older versions take up.
    pub older_bytes: u64,
    /// Space older versions were allowed: the share in Keep, or less when the
    /// newest image needed the room.
    pub older_max: u64,
}

pub fn load_image_versions(id: &str) -> ImageVersions {
    std::fs::read_to_string(app_dir().join("state").join(format!("{id}.versions.json")))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_image_versions(id: &str, v: &ImageVersions) {
    if let Ok(j) = serde_json::to_string_pretty(v) {
        let _ = write_atomic(&app_dir().join("state").join(format!("{id}.versions.json")), j.as_bytes());
    }
}

/// One run per job at a time (GUI and scheduled task may overlap). The lock
/// file holds the running process's id and how it was started, so a run that
/// died (Robo-Backup closed, or the PC restarted) doesn't block the job.
pub struct RunLock(PathBuf);

fn lock_path(id: &str) -> PathBuf {
    app_dir().join("state").join(format!("{id}.lock"))
}

struct LockInfo {
    started: std::time::SystemTime,
    pid: Option<u32>,
    scheduled: bool,
    alive: bool,
    /// Taken before Windows last started.
    before_boot: bool,
}

/// A run that started but never finished.
pub struct Interrupted {
    pub started: chrono::NaiveDateTime,
    pub scheduled: bool,
    pub message: String,
}

fn read_lock(p: &Path) -> Option<LockInfo> {
    let started = std::fs::metadata(p).ok()?.modified().ok()?;
    let text = std::fs::read_to_string(p).unwrap_or_default();
    let mut words = text.split_whitespace();
    let pid = words.next().and_then(|w| w.parse().ok());
    // Locks from before 0.7 are empty; most runs are scheduled ones.
    let scheduled = words.next() != Some("manual");
    let before_boot = boot_time().is_some_and(|b| started < b);
    let too_old = started.elapsed().is_ok_and(|e| e.as_secs() > 12 * 3600);
    let alive = !before_boot && !too_old && pid.is_none_or(|pid| process_alive(pid, started));
    Some(LockInfo { started, pid, scheduled, alive, before_boot })
}

/// If the job's lock belongs to a run that died, remove it and say so. Safe
/// to call from the window and a starting run at once: only one gets it.
pub fn clear_dead_lock(id: &str) -> Option<Interrupted> {
    let p = lock_path(id);
    let info = read_lock(&p)?;
    if info.alive {
        return None;
    }
    let claimed = p.with_extension(format!("lock-dead-{}", std::process::id()));
    std::fs::rename(&p, &claimed).ok()?;
    let _ = std::fs::remove_file(&claimed);
    let started = chrono::DateTime::<chrono::Local>::from(info.started).naive_local();
    let why = if info.before_boot { "the PC restarted during the backup" } else { "Robo-Backup stopped during the backup" };
    Some(Interrupted { started, scheduled: info.scheduled, message: format!("Didn't finish: {why} (started {})", started.format("%H:%M")) })
}

/// A run of this job is going on right now, here or in the background.
pub fn is_running(id: &str) -> bool {
    read_lock(&lock_path(id)).is_some_and(|l| l.alive)
}

impl RunLock {
    /// Take the job's lock. Also returns a run that died holding it.
    /// None if another run is going on.
    pub fn acquire(id: &str, scheduled: bool) -> Option<(RunLock, Option<Interrupted>)> {
        use std::io::Write;
        let p = lock_path(id);
        let _ = std::fs::create_dir_all(p.parent().unwrap());
        let dead = clear_dead_lock(id);
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&p).ok()?;
        let _ = write!(f, "{} {}", std::process::id(), if scheduled { "scheduled" } else { "manual" });
        Some((RunLock(p), dead))
    }
}

/// When Windows last started.
#[cfg(windows)]
fn boot_time() -> Option<std::time::SystemTime> {
    let up = unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() };
    std::time::SystemTime::now().checked_sub(std::time::Duration::from_millis(up))
}

#[cfg(not(windows))]
fn boot_time() -> Option<std::time::SystemTime> {
    None
}

/// Process `pid` is running, and is the one that took a lock at `locked`
/// (not a later process that got the same id).
#[cfg(windows)]
fn process_alive(pid: u32, locked: std::time::SystemTime) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED, FILETIME, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            // Not allowed to look means it exists; gone means it doesn't.
            return GetLastError() == ERROR_ACCESS_DENIED;
        }
        let mut code = 0u32;
        let running = GetExitCodeProcess(h, &mut code) != 0 && code == STILL_ACTIVE as u32;
        let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut created, mut exit, mut kernel, mut user) = (zero, zero, zero, zero);
        let same = if GetProcessTimes(h, &mut created, &mut exit, &mut kernel, &mut user) != 0 {
            // FILETIME counts 100 ns steps since 1601.
            let created = ((created.dwHighDateTime as u64) << 32 | created.dwLowDateTime as u64) / 10_000_000;
            let locked = locked.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() + 11_644_473_600).unwrap_or(u64::MAX);
            created <= locked + 2
        } else {
            true
        };
        CloseHandle(h);
        running && same
    }
}

#[cfg(not(windows))]
fn process_alive(_pid: u32, _locked: std::time::SystemTime) -> bool {
    true
}

impl Drop for RunLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Where DaVinci Resolve keeps its local project library, if it can be found.
pub fn find_resolve_library() -> Option<PathBuf> {
    let mut c = Vec::new();
    for var in ["APPDATA", "PROGRAMDATA"] {
        if let Some(base) = std::env::var_os(var) {
            let s = PathBuf::from(base).join("Blackmagic Design").join("DaVinci Resolve").join("Support");
            c.push(s.join("Resolve Project Library"));
            c.push(s.join("Resolve Disk Database"));
        }
    }
    c.into_iter().find(|p| p.is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn problems() {
        let mut j = Job { source: r"C:\a".into(), dest: r"C:\a\b".into(), ..Default::default() };
        assert!(j.problem().is_some());
        j.dest = r"C:\ab".into();
        assert!(j.problem().is_none());
        j.dest = r"c:\A\".into();
        assert!(j.problem().is_some());
    }

    #[test]
    fn image_problems() {
        let mut j = Job { method: Method::Image, source: "C:".into(), dest: r"h:\".into(), ..Default::default() };
        assert!(j.problem().is_none());
        j.dest = r"C:\Backups".into();
        assert!(j.problem().is_some());
        j.dest = r"\\nas\share".into();
        assert!(j.problem().is_some());
        assert_eq!(drive_of(r"c:\Users").as_deref(), Some("C:"));
        assert_eq!(drive_of("x"), None);
    }

    #[test]
    fn migrates_old_data_once() {
        let base = std::env::temp_dir().join(format!("rb_mig_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (old, new) = (base.join(OLD_DIR), base.join(DIR));
        std::fs::create_dir_all(old.join("state")).unwrap();
        migrate(&old, &new).unwrap();
        assert!(!new.exists()); // nothing to migrate
        std::fs::write(old.join("jobs.json"), "1").unwrap();
        std::fs::write(old.join("state/a.json"), "h").unwrap();
        std::fs::write(old.join("state/a.lock"), "").unwrap();
        migrate(&old, &new).unwrap();
        assert_eq!(std::fs::read_to_string(new.join("state/a.json")).unwrap(), "h");
        assert!(!new.join("state/a.lock").exists());
        assert!(old.join("jobs.json").exists());
        // later changes in the old folder never overwrite the new one
        std::fs::write(old.join("jobs.json"), "2").unwrap();
        migrate(&old, &new).unwrap();
        assert_eq!(std::fs::read_to_string(new.join("jobs.json")).unwrap(), "1");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn names() {
        assert_eq!(sanitize("Resolve library!"), "Resolve_library");
        assert_eq!(sanitize("  "), "Backup");
    }

    #[test]
    fn repairs_saved_times() {
        let c: Config = serde_json::from_str(r#"{"jobs":[{"schedule":{"time":"wefr"}},{"schedule":{"time":"5:30"}}]}"#).unwrap();
        let c = repair_times(c);
        assert_eq!(c.jobs[0].schedule.time, "04:00");
        assert_eq!(c.jobs[1].schedule.time, "05:30");
    }

    #[test]
    fn config_roundtrip_with_missing_fields() {
        let c: Config = serde_json::from_str(r#"{"jobs":[{"id":"x","name":"A"}]}"#).unwrap();
        assert_eq!(c.jobs[0].keep_daily, 7);
        assert_eq!(c.jobs[0].method, Method::Zip);
    }
}
