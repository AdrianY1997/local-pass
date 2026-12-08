use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path as FsPath, PathBuf},
    time::SystemTime,
};

use serde_json::{json, Value};
use uuid::Uuid;

use super::{valid_release, valid_site};

pub(super) const MAX_RETAINED_RELEASES: usize = 5;
pub(super) const MAX_SITE_STORAGE_BYTES: u64 = 512 * 1024 * 1024;
pub(super) const MAX_HOST_STORAGE_BYTES: u64 = 10 * 1024 * 1024 * 1024;
pub(super) const MIN_FREE_DISK_BYTES: u64 = 1024 * 1024 * 1024;

fn invalid_data(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

pub(super) fn release_is_complete(site: &FsPath, id: &str) -> bool {
    if !valid_release(id) {
        return false;
    }
    let releases = site.join("releases");
    let Ok(releases_meta) = fs::symlink_metadata(&releases) else {
        return false;
    };
    if !releases_meta.file_type().is_dir() {
        return false;
    }
    let release = releases.join(id);
    let Ok(release_meta) = fs::symlink_metadata(&release) else {
        return false;
    };
    if !release_meta.file_type().is_dir() {
        return false;
    }
    fs::symlink_metadata(release.join("index.html"))
        .map(|meta| meta.file_type().is_file())
        .unwrap_or(false)
}

pub(super) fn current(site: &FsPath) -> io::Result<String> {
    let pointer = site.join("current");
    let metadata = fs::symlink_metadata(&pointer)?;
    if !metadata.file_type().is_file() {
        return Err(invalid_data("release pointer is not a regular file"));
    }
    let id = fs::read_to_string(pointer)?;
    if release_is_complete(site, &id) {
        Ok(id)
    } else {
        Err(invalid_data("release pointer is invalid or incomplete"))
    }
}

pub(super) struct ActivationError {
    pub(super) source: io::Error,
    pub(super) pointer_updated: bool,
}

pub(super) fn activate(site: &FsPath, id: &str) -> Result<(), ActivationError> {
    let temp = site.join(format!(".current-{}", Uuid::new_v4()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .map_err(|source| ActivationError {
            source,
            pointer_updated: false,
        })?;

    if let Err(source) = file.write_all(id.as_bytes()) {
        drop(file);
        let _ = fs::remove_file(&temp);
        return Err(ActivationError {
            source,
            pointer_updated: false,
        });
    }
    if let Err(source) = file.sync_all() {
        drop(file);
        let _ = fs::remove_file(&temp);
        return Err(ActivationError {
            source,
            pointer_updated: false,
        });
    }
    drop(file);

    if let Err(source) = fs::rename(&temp, site.join("current")) {
        let _ = fs::remove_file(&temp);
        return Err(ActivationError {
            source,
            pointer_updated: false,
        });
    }

    // Once rename succeeds, the new pointer is visible. If directory fsync
    // fails, retain the release: deleting it could leave current dangling.
    sync_dir(site).map_err(|source| ActivationError {
        source,
        pointer_updated: true,
    })
}

pub(super) fn sync_dir(path: &FsPath) -> io::Result<()> {
    File::open(path)?.sync_all()
}

pub(super) fn mark_release_created(path: &FsPath) -> io::Result<()> {
    File::open(path)?.set_times(std::fs::FileTimes::new().set_modified(SystemTime::now()))?;
    sync_dir(path)
}

pub(super) fn create_dir_durable(path: &FsPath) -> io::Result<()> {
    match fs::create_dir(path) {
        Ok(()) => {
            if let Some(parent) = path.parent() {
                sync_dir(parent)?;
            }
            Ok(())
        }
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
            let metadata = fs::symlink_metadata(path)?;
            if metadata.file_type().is_dir() {
                Ok(())
            } else {
                Err(invalid_data("expected a real directory"))
            }
        }
        Err(err) => Err(err),
    }
}

pub(super) fn sync_tree_dirs(path: &FsPath) -> io::Result<()> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            sync_tree_dirs(&entry.path())?;
        } else if !file_type.is_file() {
            return Err(invalid_data(
                "unexpected non-regular file in staging release",
            ));
        }
    }
    sync_dir(path)
}

#[cfg(unix)]
pub(super) fn acquire_process_lock(root: &FsPath) -> io::Result<File> {
    use std::os::fd::AsRawFd;

    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join(".local-paas.lock"))?;
    // flock locks are released by the kernel when this file descriptor closes
    // or the process exits, including after an unclean termination.
    // SAFETY: the descriptor is valid for the duration of this call, and flock
    // does not retain the descriptor after returning.
    let result = unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    sync_dir(root)?;
    Ok(lock)
}

#[cfg(not(unix))]
pub(super) fn acquire_process_lock(_root: &FsPath) -> io::Result<File> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "process locking and durable directory sync require a Unix filesystem",
    ))
}

#[derive(Default)]
pub(super) struct RecoveryReport {
    pub(super) removed_staging: usize,
    pub(super) removed_pointer_temps: usize,
    pub(super) invalid_sites: usize,
}

pub(super) fn recover_data_dir(root: &FsPath) -> io::Result<RecoveryReport> {
    let mut report = RecoveryReport::default();

    for site_entry in fs::read_dir(root)? {
        let site_entry = site_entry?;
        if !site_entry.file_type()?.is_dir() {
            continue;
        }
        let site = site_entry.path();
        let mut changed = false;

        for entry in fs::read_dir(&site)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let file_type = entry.file_type()?;

            if let Some(id) = name.strip_prefix(".staging-") {
                if valid_release(id) && file_type.is_dir() {
                    fs::remove_dir_all(entry.path())?;
                    report.removed_staging += 1;
                    changed = true;
                }
            } else if let Some(id) = name.strip_prefix(".current-") {
                if valid_release(id) && file_type.is_file() {
                    fs::remove_file(entry.path())?;
                    report.removed_pointer_temps += 1;
                    changed = true;
                }
            }
        }

        if changed {
            sync_dir(&site)?;
        }

        match fs::symlink_metadata(site.join("current")) {
            Ok(_) => {
                if let Err(err) = current(&site) {
                    report.invalid_sites += 1;
                    tracing::warn!(
                        event = "storage.recovery.site_offline",
                        site = %site.display(),
                        error = %err,
                    );
                }
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                // A site without a committed pointer stays offline. Never
                // guess an active release from directory ordering or timestamps.
            }
            Err(err) => return Err(err),
        }
    }

    Ok(report)
}

#[derive(Default)]
pub(super) struct GcReport {
    pub(super) removed_releases: usize,
    pub(super) freed_bytes: u64,
    pub(super) host_usage_bytes: u64,
    pub(super) host_over_quota: bool,
    pub(super) over_quota_sites: Vec<String>,
}

struct ReleaseRecord {
    site_name: String,
    id: String,
    path: PathBuf,
    bytes: u64,
    modified: SystemTime,
    active: bool,
    pending: bool,
    protected_site: bool,
    deleted: bool,
}

pub(super) fn directory_size(root: &FsPath) -> io::Result<u64> {
    let metadata = fs::symlink_metadata(root)?;
    if !metadata.file_type().is_dir() {
        return Err(invalid_data("release path is not a real directory"));
    }

    let mut pending = vec![root.to_path_buf()];
    let mut total = 0u64;
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let metadata = fs::symlink_metadata(entry.path())?;
            if metadata.file_type().is_dir() {
                pending.push(entry.path());
            } else if metadata.file_type().is_file() {
                total = total
                    .checked_add(metadata.len())
                    .ok_or_else(|| invalid_data("release size overflow"))?;
            } else {
                return Err(invalid_data("unexpected special file in release"));
            }
        }
    }
    Ok(total)
}

fn scan_release_records(
    root: &FsPath,
    pending_release: Option<(&str, &str)>,
) -> io::Result<Vec<ReleaseRecord>> {
    let mut records = Vec::new();
    for site_entry in fs::read_dir(root)? {
        let site_entry = site_entry?;
        if !site_entry.file_type()?.is_dir() {
            continue;
        }
        let site_name = site_entry
            .file_name()
            .into_string()
            .map_err(|_| invalid_data("site directory name is not UTF-8"))?;
        if !valid_site(&site_name) {
            continue;
        }
        let site_path = site_entry.path();
        let releases_path = site_path.join("releases");
        let releases_metadata = match fs::symlink_metadata(&releases_path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        if !releases_metadata.file_type().is_dir() {
            return Err(invalid_data("releases path is not a real directory"));
        }

        // A missing or corrupt current pointer is ambiguous. Preserve every
        // release for that site rather than guessing which one is disposable.
        let active = current(&site_path).ok();
        let protect_all = active.is_none();

        for release_entry in fs::read_dir(&releases_path)? {
            let release_entry = release_entry?;
            if !release_entry.file_type()?.is_dir() {
                return Err(invalid_data("unexpected non-directory in releases"));
            }
            let id = release_entry
                .file_name()
                .into_string()
                .map_err(|_| invalid_data("release id is not UTF-8"))?;
            if !valid_release(&id) {
                return Err(invalid_data("unexpected entry in releases directory"));
            }
            let path = release_entry.path();
            let metadata = fs::symlink_metadata(&path)?;
            let bytes = directory_size(&path)?;
            let modified = metadata.modified()?;
            let pending = pending_release
                .map(|(pending_site, pending_id)| pending_site == site_name && pending_id == id)
                .unwrap_or(false);
            records.push(ReleaseRecord {
                site_name: site_name.clone(),
                id: id.clone(),
                path,
                bytes,
                modified,
                active: active.as_deref() == Some(id.as_str()),
                pending,
                protected_site: protect_all,
                deleted: false,
            });
        }
    }
    Ok(records)
}

fn usage_by_site(records: &[ReleaseRecord]) -> BTreeMap<String, u64> {
    let mut usage = BTreeMap::new();
    for record in records.iter().filter(|record| !record.deleted) {
        usage
            .entry(record.site_name.clone())
            .and_modify(|bytes: &mut u64| *bytes = bytes.saturating_add(record.bytes))
            .or_insert(record.bytes);
    }
    usage
}

fn host_usage(records: &[ReleaseRecord]) -> u64 {
    records
        .iter()
        .filter(|record| !record.deleted)
        .fold(0u64, |total, record| total.saturating_add(record.bytes))
}

fn remove_release_record(
    records: &mut [ReleaseRecord],
    index: usize,
    report: &mut GcReport,
) -> io::Result<()> {
    let path = records[index].path.clone();
    let bytes = records[index].bytes;
    let releases_path = path
        .parent()
        .ok_or_else(|| invalid_data("release has no parent directory"))?;
    fs::remove_dir_all(&path)?;
    sync_dir(releases_path)?;
    records[index].deleted = true;
    report.removed_releases += 1;
    report.freed_bytes = report.freed_bytes.saturating_add(bytes);
    Ok(())
}

pub(super) fn collect_garbage_with_limits(
    root: &FsPath,
    pending_release: Option<(&str, &str)>,
    retain_releases: usize,
    site_quota_bytes: u64,
    host_quota_bytes: u64,
) -> io::Result<GcReport> {
    let mut records = scan_release_records(root, pending_release)?;
    let mut report = GcReport::default();

    let mut by_site: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, record) in records.iter().enumerate() {
        by_site
            .entry(record.site_name.clone())
            .or_default()
            .push(index);
    }

    // First apply count-based retention. Always preserve the active release,
    // the release currently being published, and every release in an
    // ambiguous/offline site.
    let mut retention_candidates = Vec::new();
    for indices in by_site.values_mut() {
        indices.sort_by(|left, right| {
            records[*right]
                .modified
                .cmp(&records[*left].modified)
                .then_with(|| records[*right].id.cmp(&records[*left].id))
        });
        for (position, index) in indices.iter().copied().enumerate() {
            let record = &records[index];
            if position >= retain_releases
                && !record.active
                && !record.pending
                && !record.protected_site
            {
                retention_candidates.push(index);
            }
        }
    }
    for index in retention_candidates {
        remove_release_record(&mut records, index, &mut report)?;
    }

    // Then enforce each site's byte quota by removing its oldest disposable
    // releases. The active and pending releases are never candidates.
    let site_usage = usage_by_site(&records);
    for (site_name, mut used) in site_usage {
        if used <= site_quota_bytes {
            continue;
        }
        let mut candidates: Vec<usize> = records
            .iter()
            .enumerate()
            .filter(|(_, record)| {
                record.site_name == site_name
                    && !record.deleted
                    && !record.active
                    && !record.pending
                    && !record.protected_site
            })
            .map(|(index, _)| index)
            .collect();
        candidates.sort_by(|left, right| {
            records[*left]
                .modified
                .cmp(&records[*right].modified)
                .then_with(|| records[*left].id.cmp(&records[*right].id))
        });
        for index in candidates {
            if used <= site_quota_bytes {
                break;
            }
            let bytes = records[index].bytes;
            remove_release_record(&mut records, index, &mut report)?;
            used = used.saturating_sub(bytes);
        }
    }

    // Finally enforce the host-wide quota across all sites, oldest first.
    let mut used = host_usage(&records);
    if used > host_quota_bytes {
        let mut candidates: Vec<usize> = records
            .iter()
            .enumerate()
            .filter(|(_, record)| {
                !record.deleted && !record.active && !record.pending && !record.protected_site
            })
            .map(|(index, _)| index)
            .collect();
        candidates.sort_by(|left, right| {
            records[*left]
                .modified
                .cmp(&records[*right].modified)
                .then_with(|| records[*left].site_name.cmp(&records[*right].site_name))
                .then_with(|| records[*left].id.cmp(&records[*right].id))
        });
        for index in candidates {
            if used <= host_quota_bytes {
                break;
            }
            let bytes = records[index].bytes;
            remove_release_record(&mut records, index, &mut report)?;
            used = used.saturating_sub(bytes);
        }
    }

    let final_site_usage = usage_by_site(&records);
    report.host_usage_bytes = host_usage(&records);
    report.host_over_quota = report.host_usage_bytes > host_quota_bytes;
    report.over_quota_sites = final_site_usage
        .into_iter()
        .filter(|(_, bytes)| *bytes > site_quota_bytes)
        .map(|(site, _)| site)
        .collect();
    Ok(report)
}

pub(super) fn collect_garbage(
    root: &FsPath,
    pending_release: Option<(&str, &str)>,
) -> io::Result<GcReport> {
    collect_garbage_with_limits(
        root,
        pending_release,
        MAX_RETAINED_RELEASES,
        MAX_SITE_STORAGE_BYTES,
        MAX_HOST_STORAGE_BYTES,
    )
}

#[derive(Default)]
pub(super) struct SiteSummary {
    pub(super) current_release: Option<String>,
    pub(super) release_count: usize,
    pub(super) used_bytes: u64,
}

/// Returns filesystem-derived deployment state for one catalog entry.
/// A missing site is represented as offline; malformed release contents fail closed.
pub(super) fn site_summary(root: &FsPath, site_name: &str) -> io::Result<SiteSummary> {
    if !valid_site(site_name) {
        return Err(invalid_data("invalid site name"));
    }

    let site = root.join(site_name);
    let site_metadata = match fs::symlink_metadata(&site) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(SiteSummary::default())
        }
        Err(error) => return Err(error),
    };
    if !site_metadata.file_type().is_dir() {
        return Err(invalid_data("site path is not a real directory"));
    }

    let releases_path = site.join("releases");
    let releases_metadata = match fs::symlink_metadata(&releases_path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(SiteSummary::default())
        }
        Err(error) => return Err(error),
    };
    if !releases_metadata.file_type().is_dir() {
        return Err(invalid_data("releases path is not a real directory"));
    }

    let mut summary = SiteSummary::default();
    for entry in fs::read_dir(&releases_path)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            return Err(invalid_data("unexpected non-directory in releases"));
        }
        let id = entry
            .file_name()
            .into_string()
            .map_err(|_| invalid_data("release id is not UTF-8"))?;
        if !valid_release(&id) {
            return Err(invalid_data("unexpected entry in releases directory"));
        }
        let bytes = directory_size(&entry.path())?;
        summary.release_count += 1;
        summary.used_bytes = summary.used_bytes.saturating_add(bytes);
    }

    summary.current_release = current(&site).ok();
    Ok(summary)
}

pub(super) fn storage_usage(root: &FsPath) -> io::Result<(u64, Vec<Value>)> {
    let records = scan_release_records(root, None)?;
    let mut sites: BTreeMap<String, (u64, usize)> = BTreeMap::new();
    for record in records.iter() {
        let entry = sites.entry(record.site_name.clone()).or_insert((0, 0));
        entry.0 = entry.0.saturating_add(record.bytes);
        entry.1 = entry.1.saturating_add(1);
    }
    let host_bytes = host_usage(&records);
    let site_values = sites
        .into_iter()
        .map(|(site, (used_bytes, release_count))| {
            json!({
                "site": site,
                "used_bytes": used_bytes,
                "quota_bytes": MAX_SITE_STORAGE_BYTES,
                "release_count": release_count
            })
        })
        .collect();
    Ok((host_bytes, site_values))
}

#[cfg(unix)]
pub(super) fn available_disk_bytes(path: &FsPath) -> io::Result<u64> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};

    let path = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| invalid_data("invalid data directory path"))?;
    let mut stats = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: path is a valid NUL-terminated C string and stats points to
    // writable storage for the statvfs result.
    let result = unsafe { libc::statvfs(path.as_ptr(), stats.as_mut_ptr()) };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: statvfs initialized stats after returning success.
    let stats = unsafe { stats.assume_init() };
    Ok(stats.f_bavail.saturating_mul(stats.f_frsize))
}

#[cfg(not(unix))]
pub(super) fn available_disk_bytes(_path: &FsPath) -> io::Result<u64> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "disk reserve checks require a Unix filesystem",
    ))
}
