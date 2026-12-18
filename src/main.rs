// Robo-Backup v0.7.0 - folder backup tool with scheduled background runs.
//
//   robo-backup.exe              opens the window
//   robo-backup.exe --run <id>   runs one backup job without a window
//                            (this is what the scheduled tasks start)
#![cfg_attr(windows, windows_subsystem = "windows")]

mod engine;
mod image;
mod robo;
mod runner;
mod sched;
mod store;
mod theme;

use chrono::{Local, NaiveDateTime};
use eframe::egui::{self, Color32, RichText};
use engine::{Backup, Event};
use robo::{help, human_bytes, Purpose};
use runner::Control;
use sched::TaskInfo;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use store::{Config, Job, Method, Repeat, RunRecord, State, Weekday};
use theme::{palette, Palette};

const VERSION: &str = env!("CARGO_PKG_VERSION");

// ---------------------------------------------------------------------------
// Time wording
// ---------------------------------------------------------------------------

fn now() -> NaiveDateTime {
    Local::now().naive_local()
}

/// "today at 04:00", "yesterday at 04:00", "on Mon 16 Nov at 04:00"
fn when_past(t: NaiveDateTime, now: NaiveDateTime) -> String {
    let hm = t.format("%H:%M");
    let days = (now.date() - t.date()).num_days();
    match days {
        0 => format!("today at {hm}"),
        1 => format!("yesterday at {hm}"),
        _ => format!("on {} at {hm}", t.format("%a %-d %b")),
    }
}

/// "today at 04:00", "tomorrow at 04:00", "on Sunday at 04:00"
fn when_future(t: NaiveDateTime, now: NaiveDateTime) -> String {
    let hm = t.format("%H:%M");
    match (t.date() - now.date()).num_days() {
        0 => format!("today at {hm}"),
        1 => format!("tomorrow at {hm}"),
        _ => format!("on {} at {hm}", t.format("%A")),
    }
}

/// List label: "Today, 04:00", "Yesterday, 04:00", "Mon 16 Nov, 04:00"
fn list_label(t: NaiveDateTime, now: NaiveDateTime) -> String {
    let hm = t.format("%H:%M");
    match (now.date() - t.date()).num_days() {
        0 => format!("Today, {hm}"),
        1 => format!("Yesterday, {hm}"),
        _ => format!("{}, {hm}", t.format("%a %-d %b")),
    }
}

// ---------------------------------------------------------------------------
// Status
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Tone {
    Ok,
    Warn,
    Error,
    Neutral,
}

/// Fill and text of a status card.
fn tone_colors(t: Tone, p: &Palette) -> (Color32, Color32) {
    match t {
        Tone::Ok => (p.ok_bg, p.ok),
        Tone::Warn => (p.warn_bg, p.warn),
        Tone::Error => (p.error_bg, p.error),
        Tone::Neutral => (p.control, p.text),
    }
}

/// Status dot and words on the window background.
fn tone_text(t: Tone, p: &Palette) -> Color32 {
    if t == Tone::Neutral {
        p.muted
    } else {
        tone_colors(t, p).1
    }
}

struct Status {
    tone: Tone,
    title: String,
    detail: String,
    short: String, // sidebar
    /// Confirmation line about the last scheduled (background) run.
    scheduled: String,
}

/// `stale`: the command of a scheduled task that starts another copy of Robo-Backup.
fn job_status(job: &Job, state: &State, task: Option<&TaskInfo>, stale: Option<&String>, now: NaiveDateTime) -> Status {
    let scheduled = if job.schedule.enabled || state.last_scheduled().is_some() {
        match state.last_scheduled() {
            Some(r) => {
                let t = r.finished_time().map(|t| when_past(t, now)).unwrap_or_default();
                let res = if !r.ok { "failed" } else if r.warnings > 0 { "finished with problems" } else { "OK" };
                format!("Last scheduled run: {t}, {res}")
            }
            None => "No scheduled run yet".into(),
        }
    } else {
        String::new()
    };
    let mk = |tone, title: String, detail: String, short: &str| Status { tone, title, detail, short: short.to_string(), scheduled: scheduled.clone() };
    if let Some(p) = job.problem() {
        return mk(Tone::Neutral, "Not set up yet".into(), p, "Not set up");
    }
    let next = if job.schedule.enabled {
        sched::next_run(&job.schedule, now).map(|t| format!("Next backup {}", when_future(t, now))).unwrap_or_default()
    } else {
        "Automatic backup is off".into()
    };
    let last = state.last();
    let last_time = last.and_then(|r| r.finished_time());

    if !engine::dest_drive_available(&job.dest) {
        return mk(
            Tone::Warn,
            format!("Backup drive {} isn't connected", engine::drive_label(&job.dest)),
            "Backups can't run until it's back.".into(),
            "Drive missing",
        );
    }
    if job.schedule.enabled && task.is_some_and(|t| !t.exists) {
        return mk(
            Tone::Warn,
            "The scheduled task is missing in Windows".into(),
            "Press Fix to create it again.".into(),
            "Task missing",
        );
    }
    if let Some(cmd) = stale {
        let old_exe = cmd.split(" --run").next().unwrap_or(cmd).trim().trim_matches('"');
        let gone = !std::path::Path::new(old_exe).is_file();
        return mk(
            if gone { Tone::Error } else { Tone::Warn },
            "The schedule starts another copy of Robo-Backup".into(),
            format!(
                "It runs {old_exe}{} Press Fix to make it start this copy.",
                if gone { ", which no longer exists, so scheduled backups fail." } else { "." }
            ),
            "Needs fix",
        );
    }
    let Some(last) = last else {
        return mk(Tone::Neutral, "Not backed up yet".into(), format!("Press Back up now to make the first backup. {next}."), "Never run");
    };
    let when = last_time.map(|t| when_past(t, now)).unwrap_or_default();
    let short_when = last_time.map(|t| list_label(t, now)).unwrap_or_default();
    if !last.ok {
        return mk(Tone::Error, format!("Last backup failed {when}"), last.message.clone(), "Failed");
    }
    if job.schedule.enabled {
        let enabled_since = NaiveDateTime::parse_from_str(&job.schedule.enabled_at, "%Y-%m-%d %H:%M:%S").ok();
        if let Some(due) = sched::previous_due(&job.schedule, now) {
            if sched::missed(due, last_time, now, enabled_since) {
                return mk(
                    Tone::Warn,
                    format!("The backup due {} didn't run", when_past(due, now)),
                    format!("Last backup was {when}. Was the PC switched off? {next}."),
                    "Missed",
                );
            }
        }
    }
    let how = if last.scheduled { "by schedule" } else { "manually" };
    if last.warnings > 0 {
        return mk(Tone::Warn, format!("Backed up {when}, with problems"), last.message.clone(), &short_when);
    }
    mk(
        Tone::Ok,
        format!("Backed up {when}"),
        format!("{} · {how} · {next}", if last.size > 0 { human_bytes(last.size) } else { last.message.clone() }),
        &short_when,
    )
}

// ---------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Field {
    Name,
    Source,
    Dest,
    How,
    When,
    Keep,
    Exclude,
}

enum Msg {
    Ev(Event),
    BackupDone(Option<RunRecord>),
    RestoreDone(Result<PathBuf, String>),
}

fn window_title(pct: Option<u32>) -> String {
    match pct {
        Some(p) => format!("{p}% · Robo-Backup v{VERSION}"),
        None => format!("Robo-Backup v{VERSION}"),
    }
}

#[derive(PartialEq)]
enum RunKind {
    Backup,
    Restore,
}

struct Running {
    job_id: String,
    kind: RunKind,
    rx: Receiver<Msg>,
    ctl: Control,
    phase: String,
    total: Option<(u64, u64)>,
    done: (u64, u64),
}

impl Running {
    /// 0 to 1, once the total is known.
    fn fraction(&self) -> Option<f32> {
        let (files, bytes) = self.total?;
        let f = if bytes > 0 {
            self.done.1 as f32 / bytes as f32
        } else if files > 0 {
            self.done.0 as f32 / files as f32
        } else {
            1.0
        };
        Some(f.clamp(0.0, 1.0))
    }
}

/// "Imaging C: 42%" -> 42
fn background_percent(progress: &str) -> Option<f32> {
    progress.rsplit(' ').next()?.strip_suffix('%')?.parse().ok()
}

struct App {
    cfg: Config,
    states: HashMap<String, State>,
    tasks: HashMap<String, TaskInfo>,
    sel: Option<usize>,
    edit: Option<Field>,
    run: Option<Running>,
    live_log: VecDeque<String>,
    notice: Option<(Tone, String)>,
    restored: Option<PathBuf>,
    backups: Option<(String, Vec<Backup>, Instant)>,
    confirm_delete: bool,
    open_details: bool,
    last_poll: Instant,
    resolve_lib: Option<PathBuf>,
    /// This window runs with administrator rights.
    elevated: bool,
    /// Progress of runs going on in another process (scheduled task), by job id.
    bg: HashMap<String, String>,
    /// Jobs whose scheduled task starts another copy of Robo-Backup: job id ->
    /// the command the task runs now.
    stale: HashMap<String, String>,
    /// Job whose Fix needs administrator rights.
    fix_admin: Option<String>,
    /// When to look at the tasks again after an admin fix.
    recheck_at: Option<Instant>,
    /// Window title as last set (it shows the percentage during a run).
    title: String,
}

impl App {
    fn new() -> Self {
        let cfg = store::load_config();
        let sel = cfg
            .selected
            .as_ref()
            .and_then(|id| cfg.jobs.iter().position(|j| &j.id == id))
            .or(if cfg.jobs.is_empty() { None } else { Some(0) });
        let mut app = App {
            cfg,
            states: HashMap::new(),
            tasks: HashMap::new(),
            sel,
            edit: None,
            run: None,
            live_log: VecDeque::new(),
            notice: None,
            restored: None,
            backups: None,
            confirm_delete: false,
            open_details: false,
            last_poll: Instant::now(),
            resolve_lib: store::find_resolve_library(),
            elevated: image::is_elevated(),
            bg: HashMap::new(),
            stale: HashMap::new(),
            fix_admin: None,
            recheck_at: None,
            title: window_title(None),
        };
        app.reload_states();
        app.check_tasks();
        app
    }

    fn reload_states(&mut self) {
        self.bg.clear();
        let own = self.run.as_ref().map(|r| r.job_id.clone());
        for j in &self.cfg.jobs {
            // A run that died (PC restarted, Robo-Backup closed) shows as
            // failed right away, and doesn't block Back up now.
            if own.as_deref() != Some(j.id.as_str()) {
                if let Some(d) = store::clear_dead_lock(&j.id) {
                    engine::record_interrupted(&j.id, d);
                }
            }
            self.states.insert(j.id.clone(), store::load_state(&j.id));
            if own.as_deref() != Some(j.id.as_str()) {
                if let Some(p) = store::background_progress(&j.id) {
                    self.bg.insert(j.id.clone(), p);
                }
            }
        }
    }

    /// Ask Task Scheduler about every scheduled job and note the ones whose
    /// task is missing or starts another copy of this program (exe moved or
    /// updated). Nothing is changed here: the user fixes it with a click, so
    /// Robo-Backup never edits scheduled tasks behind their back.
    fn check_tasks(&mut self) {
        let exe = std::env::current_exe().map(|p| p.to_string_lossy().to_lowercase()).unwrap_or_default();
        self.stale.clear();
        for j in &self.cfg.jobs {
            if !(j.schedule.enabled && j.is_complete()) {
                continue;
            }
            let info = sched::query(&j.task_name);
            if info.exists && !info.command.to_lowercase().contains(&exe) {
                self.stale.insert(j.id.clone(), info.command.clone());
            }
            self.tasks.insert(j.id.clone(), info);
        }
    }

    /// "Fix": register job `i`'s task again so it starts this program.
    /// A task made with administrator rights can only be changed with them;
    /// then the user gets "Fix as administrator" (see `fix_as_admin`).
    fn fix_task(&mut self, i: usize) {
        self.notice = None;
        self.commit(i);
        let id = self.cfg.jobs[i].id.clone();
        let failed = matches!(self.notice, Some((Tone::Error, _)));
        if failed && !self.elevated {
            let details = self.notice.take().map(|(_, t)| t).unwrap_or_default();
            self.fix_admin = Some(id);
            self.notice = Some((
                Tone::Warn,
                format!("This task was set up with administrator rights, so fixing it needs them too.\nPress Fix as administrator; Windows asks for permission first.\n{details}"),
            ));
            return;
        }
        if !failed && self.tasks.get(&id).is_some_and(|t| t.exists) {
            self.stale.remove(&id);
            if self.notice.is_none() {
                self.notice = Some((Tone::Ok, "Scheduled task fixed: it now starts this copy of Robo-Backup.".into()));
            }
        }
    }

    /// Run `robo-backup.exe --fix <id>` with administrator rights, then look at
    /// the task again a few seconds later.
    fn fix_as_admin(&mut self, i: usize) {
        let id = self.cfg.jobs[i].id.clone();
        self.save();
        if image::relaunch_as_admin(&format!("--fix {id}")) {
            self.notice = Some((Tone::Neutral, "Fixing the scheduled task with administrator rights…".into()));
            self.recheck_at = Some(Instant::now() + Duration::from_secs(3));
        } else {
            self.notice = Some((Tone::Warn, "Windows didn't give administrator rights, so the task wasn't changed.".into()));
        }
    }

    /// After an admin fix: re-read the jobs file (the elevated copy updated
    /// it) and the tasks, and say how it went.
    fn finish_admin_fix(&mut self) {
        self.recheck_at = None;
        let disk = store::load_config();
        for j in self.cfg.jobs.iter_mut() {
            if let Some(d) = disk.jobs.iter().find(|d| d.id == j.id) {
                j.task_name = d.task_name.clone();
            }
        }
        self.check_tasks();
        if let Some(id) = self.fix_admin.take() {
            let ok = !self.stale.contains_key(&id) && self.tasks.get(&id).is_some_and(|t| t.exists);
            self.notice = Some(if ok {
                (Tone::Ok, "Scheduled task fixed: it now starts this copy of Robo-Backup.".into())
            } else {
                self.fix_admin = Some(id.clone());
                let last = store::log_tail(&id, 1).pop().unwrap_or_default();
                (Tone::Error, format!("The task still isn't fixed.\n{last}"))
            });
        }
    }

    fn save(&mut self) {
        self.cfg.selected = self.sel.and_then(|i| self.cfg.jobs.get(i)).map(|j| j.id.clone());
        if let Err(e) = store::save_config(&self.cfg) {
            self.notice = Some((Tone::Error, format!("Couldn't save settings: {e}")));
        }
    }

    /// Save, and bring Task Scheduler in line with job `i`.
    fn commit(&mut self, i: usize) {
        let j = &mut self.cfg.jobs[i];
        let res = sched::sync(j);
        let id = j.id.clone();
        let name = j.task_name.clone();
        match res {
            Ok(Some(msg)) => self.notice = Some((Tone::Warn, msg)),
            Ok(None) => {}
            Err(e) => self.notice = Some((Tone::Error, e)),
        }
        self.tasks.insert(id, sched::query(&name));
        self.backups = None;
        self.save();
    }

    fn busy(&self) -> bool {
        self.run.is_some()
    }

    fn start_backup(&mut self, ctx: &egui::Context, i: usize) {
        let job = self.cfg.jobs[i].clone();
        let (tx, rx) = channel();
        let ctl = Control::default();
        let c2 = ctl.clone();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let txe = tx.clone();
            let r = engine::execute(&job, false, &c2, &mut |e| {
                let _ = txe.send(Msg::Ev(e));
            });
            let _ = tx.send(Msg::BackupDone(r));
            ctx2.request_repaint();
        });
        self.live_log.clear();
        self.restored = None;
        self.notice = None;
        self.run = Some(Running { job_id: self.cfg.jobs[i].id.clone(), kind: RunKind::Backup, rx, ctl, phase: "Starting…".into(), total: None, done: (0, 0) });
    }

    /// "Back up now". A drive image needs admin: without it, start the job's
    /// scheduled task instead (it has the rights) and follow its progress.
    fn back_up_now(&mut self, ctx: &egui::Context, i: usize) {
        let job = &self.cfg.jobs[i];
        if job.method != Method::Image || self.elevated {
            self.start_backup(ctx, i);
            return;
        }
        let id = job.id.clone();
        if store::is_running(&id) {
            self.notice = Some((Tone::Ok, "This backup is already running in the background. Progress shows here.".into()));
            self.bg.entry(id).or_insert_with(|| "Backing up…".into());
            return;
        }
        let has_task = self.tasks.get(&id).is_some_and(|t| t.exists);
        if !has_task {
            self.notice = Some((
                Tone::Warn,
                "A drive image needs administrator rights. Press \"Open as administrator\", or turn on automatic backup there once; after that, Back up now works from here too.".into(),
            ));
            return;
        }
        match sched::run_now(&job.task_name) {
            Ok(()) => {
                self.notice = Some((Tone::Ok, "Started in the background with administrator rights. Progress shows here; you can close Robo-Backup.".into()));
                self.bg.insert(id, "Starting…".into());
                self.last_poll = Instant::now();
            }
            Err(e) => self.notice = Some((Tone::Error, format!("Couldn't start the scheduled task: {e}"))),
        }
    }

    fn start_restore(&mut self, ctx: &egui::Context, i: usize, zip: PathBuf, into: PathBuf) {
        let (tx, rx) = channel();
        let ctl = Control::default();
        let c2 = ctl.clone();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let txe = tx.clone();
            let r = engine::restore(&zip, &into, &c2, &mut |e| {
                let _ = txe.send(Msg::Ev(e));
            });
            let _ = tx.send(Msg::RestoreDone(r));
            ctx2.request_repaint();
        });
        self.live_log.clear();
        self.restored = None;
        self.notice = None;
        self.run = Some(Running { job_id: self.cfg.jobs[i].id.clone(), kind: RunKind::Restore, rx, ctl, phase: "Opening backup…".into(), total: None, done: (0, 0) });
    }

    fn poll(&mut self) {
        // Pick up runs finished by the scheduler while the window is open.
        if self.recheck_at.is_some_and(|t| Instant::now() >= t) {
            self.finish_admin_fix();
        }
        let every = if self.bg.is_empty() { 5 } else { 2 };
        if self.last_poll.elapsed() > Duration::from_secs(every) {
            self.last_poll = Instant::now();
            if !self.busy() {
                self.reload_states();
                if let Some((_, _, t)) = &self.backups {
                    if t.elapsed() > Duration::from_secs(30) {
                        self.backups = None;
                    }
                }
            }
        }
        let Some(r) = &mut self.run else { return };
        let mut finished: Option<Msg> = None;
        let mut lines = Vec::new();
        for m in r.rx.try_iter() {
            match m {
                Msg::Ev(Event::Phase(p)) => r.phase = p,
                Msg::Ev(Event::Line(l)) => lines.push(l),
                Msg::Ev(Event::Total { files, bytes }) => r.total = Some((files, bytes)),
                Msg::Ev(Event::Progress { files, bytes }) => r.done = (files, bytes),
                done => finished = Some(done),
            }
        }
        for l in lines {
            if self.live_log.len() > 3000 {
                self.live_log.pop_front();
            }
            self.live_log.push_back(l);
        }
        match finished {
            Some(Msg::BackupDone(rec)) => {
                let id = self.run.take().unwrap().job_id;
                match rec {
                    None => self.notice = Some((Tone::Warn, "This job is already running (probably the scheduled backup). Try again when it's done.".into())),
                    Some(r) if !r.ok => self.open_details = true,
                    Some(_) => {}
                }
                self.states.insert(id.clone(), store::load_state(&id));
                self.backups = None;
            }
            Some(Msg::RestoreDone(res)) => {
                self.run = None;
                match res {
                    Ok(p) => self.restored = Some(p),
                    Err(e) => self.notice = Some((Tone::Error, format!("Restore failed: {e}"))),
                }
            }
            _ => {}
        }
    }

    fn new_job(&mut self, preset_resolve: bool) {
        let mut j = Job::default();
        if preset_resolve {
            if let Some(p) = &self.resolve_lib {
                j.name = "Resolve project library".into();
                j.prefix = "ResolveDB".into();
                j.source = p.display().to_string();
                j.schedule.time = "04:00".into();
            }
        }
        self.cfg.jobs.push(j);
        self.sel = Some(self.cfg.jobs.len() - 1);
        self.edit = Some(if preset_resolve { Field::Dest } else { Field::Source });
        self.backups = None;
        self.save();
    }
}

// ---------------------------------------------------------------------------
// Widgets
// ---------------------------------------------------------------------------

/// Text being typed into a time field. Refuses anything that can't become a time.
struct TimeText(String);

impl egui::TextBuffer for TimeText {
    fn is_mutable(&self) -> bool {
        true
    }

    fn as_str(&self) -> &str {
        &self.0
    }

    fn insert_text(&mut self, text: &str, at: egui::text::CharIndex) -> usize {
        let text = text.trim().replace('.', ":");
        let mut t = self.0.clone();
        t.insert_str(at.0.min(t.len()), &text); // only ASCII ever gets in, so characters are bytes
        if !sched::is_partial_time(&t) {
            return 0;
        }
        self.0 = t;
        text.len()
    }

    fn delete_char_range(&mut self, range: std::ops::Range<egui::text::CharIndex>) {
        self.0.delete_char_range(range);
    }

    fn type_id(&self) -> std::any::TypeId {
        std::any::TypeId::of::<Self>()
    }
}

/// A 24-hour time field. `time` is only ever set to a complete time; leaving
/// the field tidies what was typed ("4" becomes 04:00) or brings back the last one.
fn time_edit(ui: &mut egui::Ui, salt: &str, time: &mut String) -> egui::Response {
    let id = egui::Id::unique(("time", salt));
    let mut text = TimeText(ui.data(|d| d.get_temp(id)).unwrap_or_else(|| time.clone()));
    let r = ui.add(egui::TextEdit::singleline(&mut text).id(id.with("edit")).desired_width(70.0).hint_text("04:00"));
    if r.changed() {
        if let Some(t) = sched::finish_time(&text.0) {
            *time = t;
        }
    }
    if r.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, text.0));
    } else {
        ui.data_mut(|d| d.remove::<String>(id));
    }
    r
}

fn pick_folder(current: &str, title: &str) -> Option<String> {
    let mut d = rfd::FileDialog::new().set_title(title);
    let c = current.trim();
    if !c.is_empty() && std::path::Path::new(c).is_dir() {
        d = d.set_directory(c);
    }
    d.pick_folder().map(|p| p.display().to_string())
}

fn open_in_explorer(path: &str) {
    let _ = std::process::Command::new("explorer.exe").arg(path).spawn();
}

/// "Label    value                                Change"
fn row(ui: &mut egui::Ui, label: &str, value: &str, hover: Option<&str>, editing: bool) -> bool {
    let mut clicked = false;
    let p = palette(ui);
    theme::list_row(ui, |ui| {
        ui.spacing_mut().interact_size.y = 20.0;
        theme::cell(ui, 90.0, RichText::new(label).color(p.muted));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // While a row is open, Done is the thing to press
            let link = if editing { RichText::new("Done").color(p.accent_text) } else { RichText::new("Change") };
            if ui.link(link).clicked() {
                clicked = true;
            }
            ui.add_space(12.0);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let empty = value.trim().is_empty();
                let is_path = value.contains('\\');
                let text = match () {
                    _ if empty => RichText::new("Not chosen").color(p.muted),
                    _ if is_path => RichText::new(theme::fit_path(ui, value, ui.available_width())),
                    _ => RichText::new(value),
                };
                let r = ui.add(egui::Label::new(text).truncate());
                if let Some(h) = hover.filter(|h| !h.trim().is_empty()) {
                    r.on_hover_text(h);
                }
            });
        });
    });
    clicked
}

/// Box that opens under a row.
fn editor_frame(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let p = palette(ui);
    egui::Frame::new().fill(p.control).stroke(egui::Stroke::new(1.0, p.line)).corner_radius(8.0).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        theme::field_borders(ui);
        theme::on_card(ui);
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.visuals_mut().widgets.inactive.bg_fill = p.well;
        add(ui)
    });
    ui.add_space(4.0);
}

/// A button in an editor box. Fields there have the strong border; a button keeps its own.
fn editor_button(ui: &mut egui::Ui, button: egui::Button<'static>) -> egui::Response {
    ui.scope(|ui| {
        ui.visuals_mut().widgets.inactive.bg_stroke.color = palette(ui).control_line;
        ui.add(button)
    })
    .inner
}

/// Facts under a headline and notes in a list: one size down.
fn small(text: impl Into<String>) -> RichText {
    RichText::new(text).small()
}

fn hint(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.label(RichText::new(text).text_style(egui::TextStyle::Small).weak());
}

fn warning(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.label(RichText::new(text).text_style(egui::TextStyle::Body).color(palette(ui).warn));
}

fn checkbox_help(ui: &mut egui::Ui, v: &mut bool, label: &str, help: &str) {
    theme::checks(ui, |ui| ui.checkbox(v, label)).on_hover_text(help);
}

// ---------------------------------------------------------------------------
// Views
// ---------------------------------------------------------------------------

impl App {
    /// Lit dot, name, version, and how things stand across all jobs.
    fn header(&mut self, ui: &mut egui::Ui, pct: Option<u32>) {
        let p = palette(ui);
        let now = now();
        let problems = self
            .cfg
            .jobs
            .iter()
            .map(|j| job_status(j, self.states.get(&j.id).unwrap_or(&State::default()), self.tasks.get(&j.id), self.stale.get(&j.id), now).tone)
            .filter(|t| matches!(t, Tone::Warn | Tone::Error))
            .collect::<Vec<_>>();
        let (token, color) = if let Some(r) = &self.run {
            let what = if r.kind == RunKind::Restore { "Restoring" } else { "Backing up" };
            (pct.map(|n| format!("{what} {n}%")).unwrap_or_else(|| what.into()), p.accent_text)
        } else if !self.bg.is_empty() {
            ("Backing up".into(), p.accent_text)
        } else if !problems.is_empty() {
            let n = problems.len();
            let worst = if problems.contains(&Tone::Error) { Tone::Error } else { Tone::Warn };
            (if n == 1 { "1 job needs attention".into() } else { format!("{n} jobs need attention") }, tone_text(worst, p))
        } else {
            ("Ready".into(), p.muted)
        };
        ui.horizontal_centered(|ui| {
            theme::dot(ui, p.accent);
            ui.add_space(4.0);
            ui.label(theme::strong("Robo-Backup", 13.0));
            ui.add_space(4.0);
            ui.label(small(format!("v{VERSION}")).color(p.muted));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(theme::label(&token, color));
            });
        });
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        let p = palette(ui);
        theme::section(ui, "Backup jobs", |_| ());
        let now = now();
        let mut clicked = None;
        ui.spacing_mut().item_spacing.y = 4.0;
        for (i, j) in self.cfg.jobs.iter().enumerate() {
            let st = job_status(j, self.states.get(&j.id).unwrap_or(&State::default()), self.tasks.get(&j.id), self.stale.get(&j.id), now);
            let busy_text = self
                .run
                .as_ref()
                .filter(|r| r.job_id == j.id)
                .map(|r| if r.kind == RunKind::Restore { "Restoring…" } else { "Backing up…" })
                .or_else(|| self.bg.contains_key(&j.id).then_some("Backing up…"));
            let item = ui.scope_builder(egui::UiBuilder::new().id_salt(("job", &j.id)).sense(egui::Sense::click()), |ui| {
                ui.style_mut().interaction.selectable_labels = false;
                let fill = match () {
                    _ if self.sel == Some(i) => p.accent_soft,
                    _ if ui.response().hovered() => p.control,
                    _ => Color32::TRANSPARENT,
                };
                egui::Frame::new().fill(fill).corner_radius(8.0).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.spacing_mut().interact_size.y = 16.0;
                    ui.add(egui::Label::new(theme::strong(&j.name, 13.0)).truncate());
                    ui.horizontal(|ui| {
                        let (text, color) = match busy_text {
                            Some(t) => (t, p.accent_text),
                            None => (st.short.as_str(), tone_text(st.tone, p)),
                        };
                        theme::dot(ui, color);
                        ui.label(small(text).color(color));
                    });
                });
            });
            if item.response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                clicked = Some(i);
            }
        }
        if let Some(i) = clicked {
            if self.sel != Some(i) {
                self.sel = Some(i);
                self.edit = None;
                self.backups = None;
                self.restored = None;
                self.notice = None;
                self.confirm_delete = false;
                self.save();
            }
        }
        ui.add_space(8.0);
        if ui.add(theme::button("New backup job")).clicked() {
            self.new_job(false);
        }
    }

    fn welcome(&mut self, ui: &mut egui::Ui) {
        ui.add_space(40.0);
        ui.vertical_centered(|ui| {
            ui.heading("Back up your first folder");
            ui.add_space(6.0);
            ui.label("Pick a folder, where to save it and how often. Scheduled backups run in the background, even when Robo-Backup is closed.");
            ui.add_space(16.0);
            if self.resolve_lib.is_some() && ui.add(theme::primary(ui, "Back up the DaVinci Resolve project library")).clicked() {
                self.new_job(true);
            }
            ui.add_space(6.0);
            let other = if self.resolve_lib.is_some() { theme::button("Choose another folder") } else { theme::primary(ui, "Choose a folder") };
            if ui.add(other).clicked() {
                self.new_job(false);
            }
        });
    }

    fn status_card(&mut self, ui: &mut egui::Ui, i: usize) {
        let now = now();
        let job = &self.cfg.jobs[i];
        let p = palette(ui);
        let running = self.run.as_ref().filter(|r| r.job_id == job.id);
        let background = self.bg.get(&job.id).cloned();
        let st = job_status(job, self.states.get(&job.id).unwrap_or(&State::default()), self.tasks.get(&job.id), self.stale.get(&job.id), now);
        let needs_fix = job.schedule.enabled && job.is_complete() && (self.stale.contains_key(&job.id) || self.tasks.get(&job.id).is_some_and(|t| !t.exists));
        let mut fix = false;
        let mut fix_admin = false;
        let tone = if running.is_some() || background.is_some() { Tone::Neutral } else { st.tone };
        let (bg, fg) = tone_colors(tone, p);
        let can_run = job.problem().is_none() && !self.busy() && background.is_none();
        let mut start = false;
        let mut stop = false;
        egui::Frame::new().fill(bg).corner_radius(8.0).inner_margin(egui::Margin::same(16)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            if tone == Tone::Neutral {
                theme::on_card(ui);
            }
            if let Some(r) = running {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(16.0).color(p.accent));
                    ui.add(egui::Label::new(theme::strong(&r.phase, 15.0).color(fg)).truncate());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(theme::button("Stop")).clicked() {
                            stop = true;
                        }
                    });
                });
                if let (Some((files, bytes)), Some(frac)) = (r.total, r.fraction()) {
                    ui.add_space(6.0);
                    theme::bar(ui, frac, p.accent);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().interact_size.y = 18.0;
                        // Drive images report a percentage only (total 100, no files).
                        if !(files == 0 && bytes == 100) {
                            ui.label(small(format!("{} of {} files · {} of {}", r.done.0, files, human_bytes(r.done.1), human_bytes(bytes))).color(p.muted));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(small(format!("{:.0}%", (frac * 100.0).floor())));
                        });
                    });
                }
            } else if let Some(progress) = &background {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(16.0).color(p.accent));
                    ui.label(theme::strong("Backing up in the background", 15.0).color(fg));
                });
                ui.label(RichText::new(progress).color(fg));
                if let Some(pct) = background_percent(progress) {
                    ui.add_space(2.0);
                    theme::bar(ui, pct / 100.0, p.accent);
                    ui.add_space(2.0);
                }
                ui.add(egui::Label::new(RichText::new("Started by Windows Task Scheduler. You can close Robo-Backup; the result shows up here when it's done.").color(p.muted)).wrap());
            } else {
                // Text gets the full width; the buttons sit on their own row
                // below it, so long messages never run under them.
                ui.add(egui::Label::new(theme::strong(&st.title, 15.0).color(fg)).wrap());
                ui.add(egui::Label::new(RichText::new(&st.detail).color(fg)).wrap());
                if !st.scheduled.is_empty() {
                    ui.label(small(&st.scheduled).color(fg))
                        .on_hover_text("Runs started by Windows Task Scheduler in the background, read from the job's run history.");
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if needs_fix {
                        let admin = self.fix_admin.as_deref() == Some(job.id.as_str());
                        let (label, hover) = if admin {
                            ("Fix as administrator", "Windows asks for permission, then the task is registered again so it starts this copy of Robo-Backup.")
                        } else {
                            ("Fix", "Registers this job's scheduled task in Windows again, so it starts this copy of Robo-Backup.")
                        };
                        let b = if self.busy() { theme::button(label) } else { theme::primary(ui, label) };
                        if ui.add_enabled(!self.busy(), b).on_hover_text(hover).clicked() {
                            if admin {
                                fix_admin = true;
                            } else {
                                fix = true;
                            }
                        }
                    }
                    // Lit only when a backup is what's needed, and can work
                    let lit = can_run && !needs_fix && st.tone != Tone::Ok && engine::dest_drive_available(&job.dest);
                    let b = if lit { theme::primary(ui, "Back up now") } else { theme::button("Back up now") };
                    let why = job.problem().unwrap_or_else(|| "Another backup or restore is running.".into());
                    if ui.add_enabled(can_run, b).on_disabled_hover_text(why).clicked() {
                        start = true;
                    }
                });
            }
        });
        if start {
            self.back_up_now(ui.ctx(), i);
        }
        if fix {
            self.fix_task(i);
        }
        if fix_admin {
            self.fix_as_admin(i);
        }
        if stop {
            if let Some(r) = &self.run {
                r.ctl.stop();
            }
        }
    }

    fn job_view(&mut self, ui: &mut egui::Ui, i: usize) {
        ui.add(egui::Label::new(RichText::new(&self.cfg.jobs[i].name).heading()).truncate());
        ui.add_space(4.0);
        self.status_card(ui, i);
        if self.cfg.jobs[i].method == Method::Image && !self.elevated {
            let has_task = self.tasks.get(&self.cfg.jobs[i].id).is_some_and(|t| t.exists);
            ui.vertical(|ui| {
                let text = if has_task {
                    "Drive images run with administrator rights through the schedule. To change this job's settings, open Robo-Backup as administrator."
                } else {
                    "A drive image needs administrator rights to set up. Open Robo-Backup as administrator once and turn on automatic backup; after that it runs on its own."
                };
                ui.label(RichText::new(text).weak());
                if ui.add(theme::button("Open as administrator")).clicked() {
                    self.save();
                    if image::relaunch_as_admin("") {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    } else {
                        self.notice = Some((Tone::Warn, "Windows didn't start Robo-Backup as administrator.".into()));
                    }
                }
            });
        }
        if let Some((tone, text)) = self.notice.clone() {
            // First line is the message; further lines are technical details.
            let (bg, fg) = tone_colors(tone, palette(ui));
            let mut lines = text.lines().filter(|l| !l.trim().is_empty());
            let head = lines.next().unwrap_or_default().to_string();
            let mut rest: Vec<&str> = Vec::new();
            for l in lines.map(|l| l.trim().trim_start_matches("ERROR: ")) {
                if !rest.contains(&l) {
                    rest.push(l);
                }
            }
            ui.add_space(6.0);
            egui::Frame::new()
                .fill(bg)
                .corner_radius(8.0)
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                            if ui.link(RichText::new("Dismiss").color(fg)).clicked() {
                                self.notice = None;
                            }
                            ui.add_space(8.0);
                            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                                ui.add(egui::Label::new(RichText::new(&head).color(fg)).wrap());
                                for l in &rest {
                                    ui.add(egui::Label::new(small(*l).color(fg)).wrap());
                                }
                            });
                        });
                    });
                });
        }
        if let Some(p) = self.restored.clone() {
            let is_resolve = self.cfg.jobs[i].source.contains("Resolve");
            let (bg, fg) = tone_colors(Tone::Ok, palette(ui));
            egui::Frame::new().fill(bg).corner_radius(8.0).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Restored").color(fg));
                ui.add(egui::Label::new(small(p.display().to_string()).color(fg)).wrap());
                if is_resolve {
                    ui.label(RichText::new("In Resolve: Project Manager > Project Libraries > Add, and choose the folder inside this one.").color(fg));
                }
                ui.horizontal(|ui| {
                    if ui.add(theme::button("Open folder")).clicked() {
                        open_in_explorer(&p.display().to_string());
                    }
                    if ui.add(theme::button("Close")).clicked() {
                        self.restored = None;
                    }
                });
            });
        }

        theme::section(ui, "Settings", |_| ());
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0; // the rows bring their own height
            self.settings_rows(ui, i);
        });
        self.backups_section(ui, i);
        self.history_section(ui, i);
        self.details_section(ui, i);

        ui.add_space(16.0);
        if !self.confirm_delete {
            if ui.add_enabled(!self.busy(), theme::button("Delete this job")).clicked() {
                self.confirm_delete = true;
            }
        } else {
            ui.label(format!(
                "Delete the job \"{}\"? Its schedule is removed from Windows. Backups already made stay where they are.",
                self.cfg.jobs[i].name
            ));
            ui.horizontal(|ui| {
                if ui.add(theme::button("Delete job")).clicked() {
                    let j = self.cfg.jobs.remove(i);
                    if !j.task_name.is_empty() {
                        let _ = sched::delete(&j.task_name);
                    }
                    self.sel = if self.cfg.jobs.is_empty() { None } else { Some(i.saturating_sub(1)) };
                    self.confirm_delete = false;
                    self.edit = None;
                    self.backups = None;
                    self.save();
                }
                if ui.add(theme::button("Cancel")).clicked() {
                    self.confirm_delete = false;
                }
            });
        }
    }

    fn settings_rows(&mut self, ui: &mut egui::Ui, i: usize) {
        let editing = self.edit;
        let toggle = |edit: &mut Option<Field>, f: Field| -> bool {
            // returns true when an edit was just closed (commit)
            if *edit == Some(f) {
                *edit = None;
                true
            } else {
                *edit = Some(f);
                false
            }
        };
        let mut commit = false;
        let resolve_lib = self.resolve_lib.clone();
        let job = &mut self.cfg.jobs[i];

        // Name
        if row(ui, "Name", job.name.as_str(), None, editing == Some(Field::Name)) {
            commit |= toggle(&mut self.edit, Field::Name);
        }
        if self.edit == Some(Field::Name) {
            editor_frame(ui, |ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut job.name).desired_width(300.0));
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    self.edit = None;
                    commit = true;
                }
            });
        }

        // Source
        if row(ui, "Back up", job.source.as_str(), Some(job.source.as_str()), editing == Some(Field::Source)) {
            commit |= toggle(&mut self.edit, Field::Source);
        }
        if self.edit == Some(Field::Source) {
            editor_frame(ui, |ui| {
                ui.horizontal(|ui| {
                    let hint = if job.method == Method::Image { "Drive to back up, like C:" } else { "Folder to back up" };
                    ui.add(egui::TextEdit::singleline(&mut job.source).desired_width(ui.available_width() - 90.0).hint_text(hint));
                    if editor_button(ui, theme::button("Browse…")).clicked() {
                        if let Some(p) = pick_folder(&job.source, hint) {
                            job.source = p;
                        }
                    }
                });
                if job.method == Method::Image {
                    if let Some(d) = store::drive_of(&job.source) {
                        job.source = d;
                    }
                    hint(ui, "The whole drive is imaged, plus whatever Windows needs to start (boot and recovery partitions).");
                }
                if let Some(lib) = &resolve_lib {
                    let lib_s = lib.display().to_string();
                    if job.source != lib_s && ui.link("Use the DaVinci Resolve project library").on_hover_text(&lib_s).clicked() {
                        job.source = lib_s;
                    }
                }
                // Name new jobs after the folder
                if job.name == "New backup" {
                    if let Some(n) = std::path::Path::new(job.source.trim()).file_name() {
                        job.name = n.to_string_lossy().to_string();
                    }
                }
                if job.prefix == "Backup" && !job.source.trim().is_empty() {
                    if let Some(n) = std::path::Path::new(job.source.trim()).file_name() {
                        job.prefix = store::sanitize(&n.to_string_lossy());
                    }
                }
            });
        }

        // Destination
        if row(ui, "To", job.dest.as_str(), Some(job.dest.as_str()), editing == Some(Field::Dest)) {
            commit |= toggle(&mut self.edit, Field::Dest);
        }
        if self.edit == Some(Field::Dest) {
            editor_frame(ui, |ui| {
                ui.horizontal(|ui| {
                    let hint = if job.method == Method::Image { "Backup drive, like H:" } else { "Where to save the backup" };
                    ui.add(egui::TextEdit::singleline(&mut job.dest).desired_width(ui.available_width() - 90.0).hint_text(hint));
                    if editor_button(ui, theme::button("Browse…")).clicked() {
                        if let Some(p) = pick_folder(&job.dest, hint) {
                            job.dest = p;
                        }
                    }
                });
                if job.method == Method::Image {
                    if let Some(d) = store::drive_of(&job.dest) {
                        job.dest = d;
                    }
                    hint(ui, "Windows saves the image in a WindowsImageBackup folder on this drive. Best on a drive used only for backups.");
                }
                if let Some(p) = job.problem() {
                    warning(ui, p);
                }
            });
        }

        // Method
        let method_help = match job.method {
            Method::Zip => help::ZIP,
            Method::Mirror => help::MIRROR,
            Method::Copy => help::COPY,
            Method::Image => help::IMAGE,
        };
        if row(ui, "How", job.method.label(), Some(method_help), editing == Some(Field::How)) {
            commit |= toggle(&mut self.edit, Field::How);
        }
        if self.edit == Some(Field::How) {
            editor_frame(ui, |ui| {
                ui.radio_value(&mut job.method, Method::Zip, Method::Zip.label()).on_hover_text(help::ZIP);
                ui.radio_value(&mut job.method, Method::Mirror, Method::Mirror.label()).on_hover_text(help::MIRROR);
                ui.radio_value(&mut job.method, Method::Copy, Method::Copy.label()).on_hover_text(help::COPY);
                let was_image = job.method == Method::Image;
                ui.radio_value(&mut job.method, Method::Image, Method::Image.label()).on_hover_text(help::IMAGE);
                if job.method == Method::Image && !was_image {
                    // Start from sensible drives: the folder's drive (or C:) and the backup's drive.
                    job.source = store::drive_of(&job.source).unwrap_or_else(|| "C:".into());
                    job.dest = store::drive_of(&job.dest).unwrap_or_default();
                    if job.name == "New backup" || job.name.trim().is_empty() {
                        job.name = format!("{} drive image", job.source);
                    }
                }
                ui.add_space(4.0);
                match job.method {
                    Method::Zip => {
                        hint(ui, format!("Files are named like {}_2026-11-18_0400.zip", job.prefix));
                    }
                    Method::Image => {
                        if let (Some(s), Some(d)) = (store::drive_of(&job.source), store::drive_of(&job.dest)) {
                            let cmd = format!("wbadmin {}", image::wbadmin_args(&s, &d).join(" "));
                            ui.add(egui::Label::new(small(cmd)).wrap());
                        }
                        if !self.elevated {
                            warning(ui, "Needs administrator rights to set up: use \"Open as administrator\" above.");
                        }
                    }
                    Method::Mirror | Method::Copy => {
                        if job.method == Method::Mirror {
                            warning(ui, "Mirror deletes files in the backup that no longer exist in the source.");
                        }
                        ui.add_space(4.0);
                        ui.label(theme::label("Robocopy options", palette(ui).muted));
                        let o = &mut job.robo;
                        ui.columns(2, |c| {
                            checkbox_help(&mut c[0], &mut o.skip_older, "Don't overwrite newer files", help::SKIP_OLDER);
                            checkbox_help(&mut c[0], &mut o.copy_dir_times, "Keep folder dates", help::DIR_TIMES);
                            checkbox_help(&mut c[0], &mut o.exclude_junctions, "Skip links and junctions", help::JUNCTIONS);
                            checkbox_help(&mut c[0], &mut o.restartable, "Resume interrupted files", help::RESTARTABLE);
                            checkbox_help(&mut c[0], &mut o.fat_times, "NAS / exFAT time tolerance", help::FAT_TIMES);
                            c[1].horizontal(|ui| {
                                checkbox_help(ui, &mut o.multithread, "Parallel copies", help::THREADS);
                                ui.add_enabled(o.multithread, egui::DragValue::new(&mut o.threads).range(1..=128)).on_hover_text(help::THREADS);
                            });
                            c[1].horizontal(|ui| {
                                ui.label("Retries").on_hover_text(help::RETRIES);
                                ui.add(egui::DragValue::new(&mut o.retries).range(0..=100)).on_hover_text(help::RETRIES);
                            });
                            c[1].horizontal(|ui| {
                                ui.label("Seconds between retries").on_hover_text(help::WAIT);
                                ui.add(egui::DragValue::new(&mut o.wait).range(0..=600)).on_hover_text(help::WAIT);
                            });
                        });
                        ui.horizontal(|ui| {
                            ui.label("Extra robocopy options").on_hover_text(help::EXTRA);
                            ui.add(egui::TextEdit::singleline(&mut o.extra).desired_width(240.0).hint_text("/COPY:DAT")).on_hover_text(help::EXTRA);
                        });
                        egui::CollapsingHeader::new("Show command").id_salt("cmd").show(ui, |ui| {
                            let cmd = format!("robocopy {}", engine::robo_args(job, Purpose::Display).join(" "));
                            ui.add(egui::Label::new(RichText::new(&cmd)).wrap());
                            if editor_button(ui, theme::button("Copy").small()).clicked() {
                                ui.ctx().copy_text(cmd);
                            }
                        });
                    }
                }
            });
        }

        // Schedule
        let when_text = if job.schedule.enabled {
            let t = sched::parse_time(&job.schedule.time).unwrap_or_else(|| job.schedule.time.clone());
            match job.schedule.repeat {
                Repeat::Daily => format!("Every day at {t}"),
                Repeat::Weekly(d) => format!("Every {} at {t}", d.name()),
            }
        } else {
            "Only when I press Back up now".into()
        };
        let task_hint = "Runs as a Windows scheduled task, in the background, even when Robo-Backup is closed. If the PC is off or asleep at that time, the backup runs as soon as it's back on.";
        if row(ui, "When", &when_text, Some(task_hint), editing == Some(Field::When)) {
            commit |= toggle(&mut self.edit, Field::When);
        }
        if self.edit == Some(Field::When) {
            editor_frame(ui, |ui| {
                let was = job.schedule.enabled;
                theme::checks(ui, |ui| ui.checkbox(&mut job.schedule.enabled, "Back up automatically")).on_hover_text(task_hint);
                if job.schedule.enabled && !was {
                    job.schedule.enabled_at = now().format("%Y-%m-%d %H:%M:%S").to_string();
                }
                ui.add_enabled_ui(job.schedule.enabled, |ui| {
                    ui.horizontal(|ui| {
                        let mut weekly = matches!(job.schedule.repeat, Repeat::Weekly(_));
                        let mut day = match job.schedule.repeat {
                            Repeat::Weekly(d) => d,
                            Repeat::Daily => Weekday::Sunday,
                        };
                        ui.radio_value(&mut weekly, false, "Every day");
                        ui.add_space(12.0);
                        ui.radio_value(&mut weekly, true, "Every week on");
                        ui.add_enabled_ui(weekly, |ui| {
                            egui::ComboBox::from_id_salt("day").selected_text(day.name()).show_ui(ui, |ui| {
                                ui.visuals_mut().selection.stroke.color = palette(ui).text;
                                for d in Weekday::ALL {
                                    ui.selectable_value(&mut day, d, d.name());
                                }
                            });
                        });
                        job.schedule.repeat = if weekly { Repeat::Weekly(day) } else { Repeat::Daily };
                    });
                    ui.horizontal(|ui| {
                        ui.label("at");
                        time_edit(ui, &job.id, &mut job.schedule.time).on_hover_text("24-hour time, like 04:00");
                    });
                });
                hint(ui, "Saved to Windows Task Scheduler when you press Done.");
            });
        }

        // Retention (zip only)
        if job.method == Method::Zip {
            let keep_text = format!("Last {} backups and {} weekly copies", job.keep_daily.max(1), job.keep_weekly);
            let keep_help = "After each backup, older zips are deleted except:\n• the newest N backups\n• the newest backup from each of the last N Sundays\nSo with 7 and 4 you can go back a week day by day, and a month week by week.";
            if row(ui, "Keep", &keep_text, Some(keep_help), editing == Some(Field::Keep)) {
                commit |= toggle(&mut self.edit, Field::Keep);
            }
            if self.edit == Some(Field::Keep) {
                editor_frame(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Newest");
                        ui.add(egui::DragValue::new(&mut job.keep_daily).range(1..=365));
                        ui.label("backups, plus");
                        ui.add(egui::DragValue::new(&mut job.keep_weekly).range(0..=104));
                        ui.label("weekly (Sunday) copies");
                    })
                    .response
                    .on_hover_text(keep_help);
                });
            }
        }
        if job.method == Method::Image {
            let d = store::drive_of(&job.dest).unwrap_or_else(|| "the backup drive".into());
            let keep_text = format!("Older versions in up to {}% of {d}", job.image_space_pct);
            let keep_help = format!(
                "The newest image always gets the room it needs first. Older versions use what's left of {d}, up to this share. When they don't fit, the oldest are deleted first.\nEvery version after the first only stores what changed, so many fit."
            );
            if row(ui, "Keep", &keep_text, Some(&keep_help), editing == Some(Field::Keep)) {
                commit |= toggle(&mut self.edit, Field::Keep);
            }
            if self.edit == Some(Field::Keep) {
                editor_frame(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Older versions may use up to");
                        ui.add(egui::DragValue::new(&mut job.image_space_pct).range(10..=90).suffix(" %"));
                        ui.label(format!("of {d}"));
                    })
                    .response
                    .on_hover_text(&keep_help);
                    hint(ui, "The newest image always gets room first. If older versions don't fit beside it, the oldest are deleted.");
                });
            }
        }

        // Exclusions (a drive image always takes the whole drive)
        if job.method == Method::Image {
            if commit {
                self.commit(i);
            }
            return;
        }
        let ex_text = {
            let n = robo::split_list(&job.exclude_files).len() + robo::split_list(&job.exclude_dirs).len();
            match n {
                0 => "Nothing".to_string(),
                1 => "1 rule".to_string(),
                _ => format!("{n} rules"),
            }
        };
        if row(ui, "Leave out", &ex_text, Some("Files and folders that are skipped"), editing == Some(Field::Exclude)) {
            commit |= toggle(&mut self.edit, Field::Exclude);
        }
        if self.edit == Some(Field::Exclude) {
            editor_frame(ui, |ui| {
                egui::Grid::new("ex").num_columns(2).show(ui, |ui| {
                    ui.label("Files").on_hover_text(help::EXCLUDE_FILES);
                    ui.add(egui::TextEdit::singleline(&mut job.exclude_files).desired_width(320.0).hint_text("e.g. *.tmp; Thumbs.db")).on_hover_text(help::EXCLUDE_FILES);
                    ui.end_row();
                    ui.label("Folders").on_hover_text(help::EXCLUDE_DIRS);
                    ui.add(egui::TextEdit::singleline(&mut job.exclude_dirs).desired_width(320.0).hint_text("e.g. CacheClip; .gallery")).on_hover_text(help::EXCLUDE_DIRS);
                    ui.end_row();
                });
            });
        }

        if commit {
            self.commit(i);
        }
    }

    fn backups_section(&mut self, ui: &mut egui::Ui, i: usize) {
        let job = self.cfg.jobs[i].clone();
        if !job.is_complete() {
            return;
        }
        if job.method == Method::Image {
            self.image_versions_section(ui, &job);
            return;
        }
        if job.method != Method::Zip {
            theme::section(ui, "Backup", |ui| {
                if ui.link("Open folder").clicked() {
                    open_in_explorer(job.dest.trim());
                }
            });
            return;
        }
        if self.backups.as_ref().is_none_or(|(id, _, _)| id != &job.id) {
            self.backups = Some((job.id.clone(), engine::list_backups(&job), Instant::now()));
        }
        let list = self.backups.as_ref().unwrap().1.clone();
        theme::section(ui, &format!("Backups · {}", list.len()), |ui| {
            if ui.link("Open folder").clicked() {
                open_in_explorer(job.dest.trim());
            }
        });
        if list.is_empty() {
            ui.label(RichText::new("No backups in this folder yet.").weak());
            return;
        }
        let now = now();
        let mut restore: Option<PathBuf> = None;
        let p = palette(ui);
        let busy = self.busy();
        theme::well(ui, |ui| {
            for b in list.iter().take(30) {
                theme::list_row(ui, |ui| {
                    theme::cell(ui, 150.0, RichText::new(list_label(b.time, now))).on_hover_text(b.path.display().to_string());
                    theme::cell_right(ui, 80.0, RichText::new(human_bytes(b.size)).color(p.muted));
                    if b.weekly {
                        ui.add_space(8.0);
                        ui.label(small("weekly").color(p.muted)).on_hover_text("Kept as one of the weekly copies");
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_enabled_ui(!busy, |ui| {
                            if ui
                                .link("Restore…")
                                .on_hover_text("Unzips this backup into a folder you choose. Nothing existing is overwritten.")
                                .on_disabled_hover_text("Another backup or restore is running.")
                                .clicked()
                            {
                                restore = Some(b.path.clone());
                            }
                        });
                    });
                });
            }
        });
        if let Some(zip) = restore {
            if let Some(into) = pick_folder("", "Restore into which folder? (a new subfolder is created)") {
                self.start_restore(ui.ctx(), i, zip, PathBuf::from(into));
            }
        }
    }

    /// Drive image versions on the backup drive, as saved by the last run,
    /// plus how full the drive is.
    fn image_versions_section(&mut self, ui: &mut egui::Ui, job: &Job) {
        let v = store::load_image_versions(&job.id);
        let d = store::drive_of(&job.dest).unwrap_or_default();
        theme::section(ui, &format!("Image versions on {d} · {}", v.versions.len()), |ui| {
            if ui.link("Open drive").clicked() {
                open_in_explorer(&format!("{d}\\"));
            }
        });
        if let Some((free, total)) = image::disk_space(&d) {
            let p = palette(ui);
            let share = total / 100 * job.image_space_pct as u64;
            let mut tip = format!(
                "The newest image always gets room first. Older versions use what's left of {d}, up to {}% ({}). When they don't fit, the oldest are deleted first.",
                job.image_space_pct,
                human_bytes(share)
            );
            if v.older_max > 0 && v.older_max + (1 << 30) < share {
                tip.push_str(&format!("\nAt the last backup the newest image needed more room, so older versions had {}.", human_bytes(v.older_max)));
            }
            let frac = |b: u64| if total > 0 { b as f32 / total as f32 } else { 0.0 };
            if v.image_bytes > 0 {
                // Newest image, then older versions, then free space.
                theme::bar_parts(ui, &[(frac(v.image_bytes), p.accent), (frac(v.older_bytes), p.muted)]).on_hover_text(&tip);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    theme::dot(ui, p.accent);
                    ui.label(small(format!("Newest image {}", human_bytes(v.image_bytes))).weak());
                    ui.add_space(6.0);
                    theme::dot(ui, p.muted);
                    ui.label(small(format!("Older versions {}", human_bytes(v.older_bytes))).weak());
                    ui.add_space(6.0);
                    ui.label(small(format!("{} free of {}", human_bytes(free), human_bytes(total))).weak());
                })
                .response
                .on_hover_text(&tip);
            } else {
                let used = total.saturating_sub(free);
                theme::bar(ui, frac(used), p.muted).on_hover_text(&tip);
                ui.label(small(format!("{} used · {} free of {}", human_bytes(used), human_bytes(free), human_bytes(total))).weak()).on_hover_text(&tip);
            }
        }
        if v.versions.is_empty() {
            ui.label(RichText::new("No image versions recorded yet. The list is read after each backup.").weak());
            return;
        }
        let now = now();
        theme::well(ui, |ui| {
            for (n, s) in v.versions.iter().take(30).enumerate() {
                let t = NaiveDateTime::parse_from_str(&format!("{s}:00"), "%Y-%m-%d %H:%M:%S").ok();
                theme::list_row(ui, |ui| {
                    theme::cell(ui, 150.0, RichText::new(t.map(|t| list_label(t, now)).unwrap_or_else(|| s.clone())));
                    ui.label(small(if n == 0 { "newest" } else if n + 1 == v.versions.len() { "oldest, deleted first" } else { "" }).weak());
                });
            }
        });
        let checked = NaiveDateTime::parse_from_str(&v.checked, "%Y-%m-%d %H:%M:%S").ok().map(|t| when_past(t, now)).unwrap_or_default();
        hint(ui, format!("Checked {checked}. To restore: Windows Recovery > Troubleshoot > System Image Recovery, or Disk Management > Attach VHD to get single files out."));
    }

    fn history_section(&mut self, ui: &mut egui::Ui, i: usize) {
        let id = self.cfg.jobs[i].id.clone();
        let hist = self.states.get(&id).map(|s| s.history.clone()).unwrap_or_default();
        let now = now();
        theme::fold(ui, ("hist", &id), "Run history", true, false, |ui| {
            if hist.is_empty() {
                ui.label(RichText::new("No runs yet. Scheduled runs show up here, even ones that ran while Robo-Backup was closed.").weak());
                return;
            }
            let p = palette(ui);
            theme::well(ui, |ui| {
                for r in hist.iter().take(10) {
                    let t = r.finished_time().map(|t| list_label(t, now)).unwrap_or_else(|| r.finished.clone());
                    let tone = if !r.ok { Tone::Error } else if r.warnings > 0 { Tone::Warn } else { Tone::Ok };
                    theme::list_row(ui, |ui| {
                        theme::cell(ui, 150.0, RichText::new(t));
                        theme::cell(ui, 80.0, RichText::new(if r.scheduled { "Scheduled" } else { "Manual" }).color(p.muted));
                        theme::cell(ui, 72.0, RichText::new(if !r.ok { "Failed" } else if r.warnings > 0 { "Problems" } else { "OK" }).color(tone_text(tone, p)));
                        ui.add(egui::Label::new(RichText::new(&r.message).color(p.muted)).truncate()).on_hover_text(&r.message);
                    });
                }
            });
        });
    }

    fn details_section(&mut self, ui: &mut egui::Ui, i: usize) {
        let id = self.cfg.jobs[i].id.clone();
        let running_here = self.run.as_ref().is_some_and(|r| r.job_id == id);
        let open = std::mem::take(&mut self.open_details);
        theme::fold(ui, ("det", &id), "Details and log", false, open, |ui| {
            let lines: Vec<String> = if running_here || !self.live_log.is_empty() {
                self.live_log.iter().cloned().collect()
            } else {
                store::log_tail(&id, 80)
            };
            ui.horizontal(|ui| {
                if ui.add(theme::button("Copy log")).clicked() {
                    ui.ctx().copy_text(lines.join("\r\n"));
                }
                if ui.add(theme::button("Open log file")).clicked() {
                    open_in_explorer(&store::log_path(&id).display().to_string());
                }
            });
            let info = self.tasks.get(&id).cloned().unwrap_or_default();
            if info.exists {
                let text = format!("Windows task: next run {} · last run {} (result {}) · {}", info.next_run, info.last_run, info.last_result, info.logon_mode);
                ui.add(egui::Label::new(small(text).weak()).wrap()).on_hover_text(&self.cfg.jobs[i].task_name);
            }
            theme::well(ui, |ui| egui::ScrollArea::vertical().max_height(220.0).stick_to_bottom(true).auto_shrink([false, true]).show(ui, |ui| {
                if lines.is_empty() {
                    ui.label(RichText::new("Nothing logged yet.").weak());
                }
                ui.spacing_mut().item_spacing.y = 2.0;
                for l in &lines {
                    let t = theme::data(l);
                    if l.contains("ERROR") || l.contains("FAILED") {
                        ui.label(t.color(ui.visuals().error_fg_color));
                    } else if l.contains("WARN") {
                        ui.label(t.color(ui.visuals().warn_fg_color));
                    } else {
                        ui.label(t);
                    }
                }
            }));
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll();
        ui.ctx().request_repaint_after(if self.busy() {
            Duration::from_millis(100)
        } else if !self.bg.is_empty() || self.recheck_at.is_some() {
            Duration::from_millis(500)
        } else {
            Duration::from_secs(5)
        });

        let pct = self.run.as_ref().and_then(|r| r.fraction()).map(|f| (f * 100.0) as u32);
        let title = window_title(pct);
        if title != self.title {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }

        theme::title_bar(ui);
        let p = palette(ui);
        let bar = |x: i8| egui::Frame::new().fill(p.bg).inner_margin(egui::Margin::symmetric(x, 0));
        egui::Panel::top("header").exact_size(40.0).resizable(false).frame(bar(16)).show(ui, |ui| self.header(ui, pct));
        egui::Panel::left("jobs").resizable(false).exact_size(240.0).frame(bar(12)).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                self.sidebar(ui);
                ui.add_space(12.0);
            });
        });
        egui::CentralPanel::default().frame(bar(0)).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                egui::Frame::new().inner_margin(egui::Margin { left: 20, right: 20, top: 14, bottom: 20 }).show(ui, |ui| {
                    ui.set_max_width(ui.available_width().min(800.0));
                    match self.sel {
                        Some(i) if i < self.cfg.jobs.len() => self.job_view(ui, i),
                        _ => self.welcome(ui),
                    }
                });
            });
        });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.save();
    }
}

/// `robo-backup.exe --run <id>`: run one job without a window (scheduled task).
fn run_headless(id: &str) -> i32 {
    let cfg = store::load_config();
    let Some(job) = cfg.jobs.iter().find(|j| j.id == id) else {
        store::append_log(id, &[format!("{} scheduled run: job {id} no longer exists", now().format("%Y-%m-%d %H:%M:%S"))]);
        return 2;
    };
    let ctl = Control::default();
    match engine::execute(job, true, &ctl, &mut |_| {}) {
        Some(r) if r.ok => 0,
        Some(_) => 1,
        None => {
            store::append_log(id, &[format!("{} scheduled run skipped: another run of this job is still going", now().format("%Y-%m-%d %H:%M:%S"))]);
            3
        }
    }
}

/// `robo-backup.exe --fix <id>` (started with administrator rights by the
/// window's "Fix as administrator"): register the job's task again so it
/// starts this exe.
fn fix_headless(id: &str) -> i32 {
    let mut cfg = store::load_config();
    let Some(job) = cfg.jobs.iter_mut().find(|j| j.id == id) else { return 2 };
    let res = sched::sync(job);
    let _ = store::save_config(&cfg);
    let when = now().format("%Y-%m-%d %H:%M:%S");
    let line = match &res {
        Ok(_) => format!("{when} Fix: scheduled task registered again for this copy of Robo-Backup"),
        Err(e) => format!("{when} Fix failed: {}", e.lines().filter(|l| !l.trim().is_empty()).last().unwrap_or(e)),
    };
    store::append_log(id, &[line]);
    if res.is_ok() { 0 } else { 1 }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    image::own_created_files();
    store::migrate_old_data();
    if let Some(pos) = args.iter().position(|a| a == "--fix") {
        let code = args.get(pos + 1).map(|id| fix_headless(id)).unwrap_or(2);
        std::process::exit(code);
    }
    if let Some(pos) = args.iter().position(|a| a == "--run") {
        let code = args.get(pos + 1).map(|id| run_headless(id)).unwrap_or(2);
        std::process::exit(code);
    }

    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).expect("icon");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(window_title(None))
            .with_icon(icon)
            .with_inner_size([980.0, 820.0])
            .with_min_inner_size([720.0, 520.0]),
        ..Default::default()
    };
    let _ = eframe::run_native(
        "Robo-Backup",
        options,
        Box::new(|cc| {
            theme::apply(&cc.egui_ctx);
            Ok(Box::new(App::new()))
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs the time field in a window that is never shown.
    fn frame(ctx: &egui::Context, time: &mut String, events: Vec<egui::Event>, focus: Option<bool>) {
        let input = egui::RawInput { events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            let r = time_edit(ui, "job", time);
            match focus {
                Some(true) => r.request_focus(),
                Some(false) => r.surrender_focus(),
                None => {}
            }
        });
        out.textures_delta.clear();
    }

    /// Select everything, type `keys` one at a time, then leave the field.
    fn typed(start: &str, keys: &str) -> String {
        let ctx = egui::Context::default();
        let mut time = start.to_string();
        frame(&ctx, &mut time, vec![], Some(true));
        frame(&ctx, &mut time, vec![], None);
        let select_all = egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        };
        frame(&ctx, &mut time, vec![select_all], None);
        for c in keys.chars() {
            frame(&ctx, &mut time, vec![egui::Event::Text(c.to_string())], None);
            assert!(sched::parse_time(&time).is_some());
        }
        frame(&ctx, &mut time, vec![], Some(false));
        frame(&ctx, &mut time, vec![], None);
        time
    }

    #[test]
    fn time_field_takes_only_times() {
        assert_eq!(typed("04:00", "wefr"), "04:00");
        assert_eq!(typed("04:00", "23:15"), "23:15");
        assert_eq!(typed("04:00", "1930"), "19:30");
        assert_eq!(typed("04:00", "7.45"), "07:45");
        assert_eq!(typed("04:00", "6"), "06:00");
        assert_eq!(typed("04:00", "2x9:75"), "02:05"); // x, 9 and 7 are refused
    }
}
