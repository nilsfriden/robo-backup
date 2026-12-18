//! Helpers for the "Full drive image" method, which uses Windows' own
//! wbadmin: admin checks, relaunching as admin, reading wbadmin output, and
//! sharing the backup drive between the newest image and older versions.

use crate::runner::{run_process, Control};
use chrono::{Local, NaiveDateTime, TimeZone, Utc};
use std::path::PathBuf;

const GIB: u64 = 1 << 30;

/// The least room older versions get (vssadmin wants at least 320 MB).
pub const MIN_OLDER: u64 = GIB;

/// The wbadmin command line for a job (also shown in the window).
pub fn wbadmin_args(source_drive: &str, dest_drive: &str) -> Vec<String> {
    vec![
        "start".into(),
        "backup".into(),
        format!("-backupTarget:{dest_drive}"),
        format!("-include:{source_drive}"),
        "-allCritical".into(),
        "-quiet".into(),
    ]
}

/// How much of the backup drive older versions may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OlderMax {
    Percent(u32),
    Bytes(u64),
}

/// vssadmin arguments that cap the space older versions may use on the
/// backup drive. `verb` is "Resize" or "Add" (Add when none is set yet).
/// Older versions are shadow copies of the backup drive: when they need more
/// than the cap, Windows deletes the oldest.
pub fn shadow_args(verb: &str, dest_drive: &str, max: OlderMax) -> Vec<String> {
    let size = match max {
        OlderMax::Percent(p) => format!("{}%", p.clamp(5, 95)),
        OlderMax::Bytes(b) => format!("{}MB", b.max(MIN_OLDER) >> 20),
    };
    vec![verb.into(), "ShadowStorage".into(), format!("/For={dest_drive}"), format!("/On={dest_drive}"), format!("/MaxSize={size}")]
}

/// The backup drive at the start of an image run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DriveSpace {
    pub total: u64,
    pub free: u64,
    /// What older versions take up now.
    pub older: u64,
    /// The newest image: the WindowsImageBackup folder.
    pub image: u64,
}

/// How a run shares the backup drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpacePlan {
    /// The new image fits. Older versions may use up to `older_max`; the
    /// oldest are deleted when they need more. `limited` when that's less
    /// than the share chosen in Keep, because the new image needs the room.
    Fits { next_image: u64, older_max: u64, limited: bool },
    /// Even with every older version deleted, the new image wouldn't fit in
    /// the `room` the drive has for it.
    TooSmall { next_image: u64, room: u64 },
}

/// Space left free beside the new image, for a size estimate that's off and
/// for other files: 3 % of the drive, at least 20 GB.
pub fn headroom(total: u64) -> u64 {
    (total / 100 * 3).max(20 * GIB)
}

/// The newest image gets the room it needs first. Older versions get what's
/// left, up to `pct` % of the drive.
pub fn plan_space(d: DriveSpace, next_image: u64, pct: u32) -> SpacePlan {
    let next = next_image.max(d.image);
    let growth = next - d.image;
    let head = headroom(d.total);
    // Whatever isn't free, older versions or the image belongs to other files
    // and stays. So older versions can have the free space plus what they use
    // now, less what the image grows by and the headroom.
    let Some(room) = (d.free + d.older).checked_sub(growth + head) else {
        return SpacePlan::TooSmall { next_image: next, room: (d.free + d.older + d.image).saturating_sub(head) };
    };
    let cap = d.total / 100 * pct.clamp(5, 95) as u64;
    SpacePlan::Fits { next_image: next, older_max: room.min(cap).max(MIN_OLDER), limited: room < cap }
}

/// The drives an image includes: the one chosen, plus the Windows drive
/// (`-allCritical` always takes what Windows needs to start).
pub fn image_drives(source_drive: &str) -> Vec<String> {
    let system = std::env::var("SystemDrive").ok().and_then(|s| crate::store::drive_of(&s)).unwrap_or_else(|| "C:".into());
    let mut v = vec![source_drive.to_string()];
    if !v.contains(&system) {
        v.push(system);
    }
    v
}

/// About how big the next image will be: the used space on its drives, less
/// the page, hibernation and swap files Windows leaves out, plus a gigabyte
/// for the boot partitions. Errs on the large side.
pub fn estimate_image(drives: &[String]) -> Option<u64> {
    let mut sum = GIB;
    for d in drives {
        let (free, total) = disk_space(d)?;
        let mut used = total.saturating_sub(free);
        for f in ["pagefile.sys", "hiberfil.sys", "swapfile.sys"] {
            if let Ok(m) = std::fs::metadata(format!("{d}\\{f}")) {
                used = used.saturating_sub(m.len());
            }
        }
        sum += used;
    }
    Some(sum)
}

/// What older versions on `drive` take up now: the shadow copy storage
/// Windows keeps for that drive on itself. Needs administrator rights.
pub fn older_versions_space(drive: &str, ctl: &Control) -> Result<u64, String> {
    // CIM gives bytes in every Windows language; vssadmin's text doesn't.
    let script = format!(
        "$v = (Get-CimInstance Win32_Volume | Where-Object DriveLetter -eq '{drive}').DeviceID; $n = 0; \
         Get-CimInstance Win32_ShadowStorage -ErrorAction Stop | Where-Object {{ $_.Volume.DeviceID -eq $v -and $_.DiffVolume.DeviceID -eq $v }} | ForEach-Object {{ $n = $_.AllocatedSpace }}; \
         'allocated=' + $n"
    );
    let args = ["-NoProfile".to_string(), "-NonInteractive".into(), "-Command".into(), format!("\"{script}\"")];
    let mut out = Vec::new();
    run_process(ctl, "powershell.exe", &args, &mut |l| out.push(l.trim().to_string()));
    if ctl.stopped() {
        return Err("Stopped".into());
    }
    parse_allocated(&out).ok_or_else(|| {
        let why: Vec<&str> = out.iter().map(|l| l.trim_start_matches("ERROR: ")).filter(|l| !l.is_empty()).take(2).collect();
        if why.is_empty() { "no answer from Windows".into() } else { why.join(" ") }
    })
}

fn parse_allocated(lines: &[String]) -> Option<u64> {
    lines.iter().find_map(|l| l.strip_prefix("allocated=")?.trim().parse().ok())
}

/// Read the backup drive's size, free space, newest image and older versions.
pub fn read_space(drive: &str, ctl: &Control) -> Result<DriveSpace, String> {
    let (free, total) = disk_space(drive).ok_or_else(|| format!("couldn't read the size of {drive}"))?;
    let older = older_versions_space(drive, ctl)?;
    let image = folder_size(&PathBuf::from(format!("{drive}\\WindowsImageBackup")));
    Ok(DriveSpace { total, free, older, image })
}

/// "Creating a backup of volume Windows (C:), copied (45%)." -> Some(45)
pub fn parse_percent(line: &str) -> Option<u64> {
    let end = line.rfind("%)")?;
    let start = line[..end].rfind('(')? + 1;
    line[start..end].trim().parse().ok().filter(|p| *p <= 100)
}

/// The part of a progress line before ", copied (45%)", for the phase text.
pub fn progress_phase(line: &str) -> String {
    let l = line.trim();
    let cut = l.rfind(", ").filter(|_| parse_percent(l).is_some()).map(|i| &l[..i]).unwrap_or(l);
    cut.trim_end_matches('.').to_string()
}

/// Version identifiers in `wbadmin get versions` output look like
/// "11/24/2026-02:00" (UTC, same format in every UI language). Returns the
/// backup times in local time, newest first.
pub fn parse_versions(text: &str) -> Vec<NaiveDateTime> {
    let mut out = Vec::new();
    for word in text.split_whitespace() {
        let w = word.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '/' && c != ':' && c != '-');
        if w.len() != 16 || w.as_bytes()[10] != b'-' {
            continue;
        }
        if let Ok(utc) = NaiveDateTime::parse_from_str(w, "%m/%d/%Y-%H:%M") {
            let local = Utc.from_utc_datetime(&utc).with_timezone(&Local).naive_local();
            if !out.contains(&local) {
                out.push(local);
            }
        }
    }
    out.sort_by(|a, b| b.cmp(a));
    out
}

/// Is this process running with administrator rights?
#[cfg(windows)]
pub fn is_elevated() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut el = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut el as *mut _ as *mut core::ffi::c_void,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        );
        CloseHandle(token);
        ok != 0 && el.TokenIsElevated != 0
    }
}

#[cfg(not(windows))]
pub fn is_elevated() -> bool {
    false
}

/// Make the user, not the Administrators group, the owner of every file and
/// folder this process (and robocopy, which inherits the token) creates.
///
/// A scheduled task for an administrator account runs with a token whose
/// default owner is BUILTIN\Administrators. Files it writes then give the
/// user only Modify, without the right to change permissions, and sync
/// clients running as the user (kDrive, OneDrive…) fail with "Access is
/// denied". Setting the token's default owner to the user's own SID is
/// always allowed, needs no privilege, and only affects new objects.
#[cfg(windows)]
pub fn own_created_files() {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        GetTokenInformation, SetTokenInformation, TokenOwner, TokenUser, TOKEN_ADJUST_DEFAULT, TOKEN_OWNER, TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_ADJUST_DEFAULT, &mut token) == 0 {
            return;
        }
        let mut len = 0u32;
        GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut len);
        // u64 buffer keeps TOKEN_USER (pointer-sized fields) aligned.
        let mut buf = vec![0u64; (len as usize).div_ceil(8).max(1)];
        if GetTokenInformation(token, TokenUser, buf.as_mut_ptr() as *mut core::ffi::c_void, len, &mut len) != 0 {
            let user = &*(buf.as_ptr() as *const TOKEN_USER);
            let owner = TOKEN_OWNER { Owner: user.User.Sid };
            SetTokenInformation(
                token,
                TokenOwner,
                &owner as *const _ as *const core::ffi::c_void,
                std::mem::size_of::<TOKEN_OWNER>() as u32,
            );
        }
        CloseHandle(token);
    }
}

#[cfg(not(windows))]
pub fn own_created_files() {}

/// Start this program again with administrator rights (Windows asks the user
/// first), with `args` ("" for the normal window). Returns true if it started.
#[cfg(windows)]
pub fn relaunch_as_admin(args: &str) -> bool {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let Ok(exe) = std::env::current_exe() else { return false };
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let verb = wide("runas");
    let file = wide(&exe.to_string_lossy());
    let params = wide(args);
    let p = if args.is_empty() { std::ptr::null() } else { params.as_ptr() };
    let r = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), p, std::ptr::null(), SW_SHOWNORMAL) };
    r as usize > 32
}

#[cfg(not(windows))]
pub fn relaunch_as_admin(_args: &str) -> bool {
    false
}

/// (free, total) bytes on the drive that holds `path`.
#[cfg(windows)]
pub fn disk_space(path: &str) -> Option<(u64, u64)> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let root = format!("{}\\", crate::store::drive_of(path)?);
    let w: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
    let (mut free, mut total, mut _all_free) = (0u64, 0u64, 0u64);
    let ok = unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut free, &mut total, &mut _all_free) };
    (ok != 0).then_some((free, total))
}

#[cfg(not(windows))]
pub fn disk_space(_path: &str) -> Option<(u64, u64)> {
    None
}

/// Total size of the files in a folder (0 if it can't be read).
pub fn folder_size(p: &std::path::Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(p) else { return 0 };
    rd.flatten()
        .map(|e| match std::fs::symlink_metadata(e.path()) {
            Ok(m) if m.is_dir() => folder_size(&e.path()),
            Ok(m) if m.is_file() => m.len(),
            _ => 0,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_lines() {
        let l = "Creating a backup of volume Windows (C:), copied (45%).";
        assert_eq!(parse_percent(l), Some(45));
        assert_eq!(progress_phase(l), "Creating a backup of volume Windows (C:)");
        assert_eq!(parse_percent("Creating a shadow copy of the volumes specified for backup..."), None);
        assert_eq!(progress_phase("Creating a shadow copy..."), "Creating a shadow copy");
    }

    #[test]
    fn versions() {
        let text = "Backup time: 11/23/2026 3:00 AM\r\nBackup target: Fixed Disk labeled Backup(H:)\r\nVersion identifier: 11/23/2026-02:00\r\nCan recover: Volume(s), File(s)\r\n\r\nBackup time: 11/24/2026 3:00 AM\r\nVersion identifier: 11/24/2026-02:00\r\n";
        let v = parse_versions(text);
        assert_eq!(v.len(), 2);
        assert!(v[0] > v[1]);
    }

    #[test]
    fn args() {
        assert_eq!(wbadmin_args("C:", "H:").join(" "), "start backup -backupTarget:H: -include:C: -allCritical -quiet");
        assert_eq!(shadow_args("Resize", "H:", OlderMax::Percent(50)).join(" "), "Resize ShadowStorage /For=H: /On=H: /MaxSize=50%");
        assert_eq!(shadow_args("Add", "H:", OlderMax::Bytes(500 * GIB)).join(" "), "Add ShadowStorage /For=H: /On=H: /MaxSize=512000MB");
        // Never below what vssadmin accepts.
        assert_eq!(shadow_args("Resize", "H:", OlderMax::Bytes(5 << 20)).join(" "), "Resize ShadowStorage /For=H: /On=H: /MaxSize=1024MB");
    }

    #[test]
    fn allocated_from_powershell() {
        assert_eq!(parse_allocated(&["allocated=946456723456".into()]), Some(946_456_723_456));
        assert_eq!(parse_allocated(&["allocated=0".into()]), Some(0));
        assert_eq!(parse_allocated(&["ERROR: Get-CimInstance : Initialization failure".into()]), None);
    }

    /// H: on 16 Dec 2026: 1863 GB, 40 GB free, newest image 945 GB, older
    /// versions 878 GB, Keep at 85 %, C: grown so the image needs ~1030 GB.
    const H: DriveSpace = DriveSpace { total: 1863 * GIB, free: 40 * GIB, older: 878 * GIB, image: 945 * GIB };

    #[test]
    fn newest_image_gets_room_first() {
        let SpacePlan::Fits { next_image, older_max, limited } = plan_space(H, 1030 * GIB, 85) else { panic!() };
        assert_eq!(next_image, 1030 * GIB);
        assert!(limited, "85 % of H: would leave no room for the new image");
        // Image + older versions + headroom fill the drive exactly.
        assert_eq!(H.total - H.free - H.older - H.image + next_image + older_max + headroom(H.total), H.total);
        assert!(older_max < 878 * GIB, "some older versions have to go");
    }

    #[test]
    fn share_applies_when_there_is_room() {
        // Plenty of room: older versions get the share chosen in Keep.
        let d = DriveSpace { total: 4000 * GIB, free: 2500 * GIB, older: 500 * GIB, image: 945 * GIB };
        assert_eq!(plan_space(d, 1000 * GIB, 30), SpacePlan::Fits { next_image: 1000 * GIB, older_max: 4000 * GIB / 100 * 30, limited: false });
    }

    #[test]
    fn image_never_counted_smaller_than_it_is() {
        // An estimate below the current image still reserves the current size.
        let SpacePlan::Fits { next_image, .. } = plan_space(H, 500 * GIB, 85) else { panic!() };
        assert_eq!(next_image, H.image);
    }

    #[test]
    fn too_small_deletes_nothing() {
        // The new image can't fit even with every older version gone.
        let d = DriveSpace { total: 1863 * GIB, free: 100 * GIB, older: 200 * GIB, image: 1500 * GIB };
        let p = plan_space(d, 1900 * GIB, 50);
        assert_eq!(p, SpacePlan::TooSmall { next_image: 1900 * GIB, room: 1800 * GIB - headroom(d.total) });
    }

    #[test]
    fn older_versions_keep_a_minimum() {
        // Just fits: older versions get the least vssadmin accepts.
        // Headroom on 1000 GB is 30 GB; the image grows 5 GB; half a GB is left.
        let d = DriveSpace { total: 1000 * GIB, free: 35 * GIB + GIB / 2, older: 0, image: 900 * GIB };
        let SpacePlan::Fits { older_max, limited, .. } = plan_space(d, 905 * GIB, 50) else { panic!() };
        assert_eq!((older_max, limited), (MIN_OLDER, true));
    }

    /// Asks Windows for real: works as administrator, and without admin must
    /// fail with Windows' own refusal (so the script reached PowerShell intact).
    /// `cargo test -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn reads_older_versions_space() {
        let drive = std::env::var("ROBO_TEST_DRIVE").unwrap_or_else(|_| "H:".into());
        let r = older_versions_space(&drive, &Control::default());
        println!("{drive}: {r:?}");
        if is_elevated() {
            assert!(r.is_ok(), "{r:?}");
        } else {
            let e = r.expect_err("needs admin");
            assert!(!e.contains("ParseError") && !e.contains("Unexpected token"), "script didn't parse: {e}");
        }
    }

    #[test]
    fn page_file_size_is_readable() {
        // The estimate leaves the page file out, so its size must be readable
        // even though Windows holds it open. Only where C: has one.
        let listed = std::fs::read_dir("C:\\").into_iter().flatten().flatten().any(|e| e.file_name().eq_ignore_ascii_case("pagefile.sys"));
        if listed {
            let m = std::fs::metadata("C:\\pagefile.sys").expect("page file size");
            assert!(m.len() > 0);
        }
    }
}
