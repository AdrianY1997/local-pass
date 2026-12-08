use std::{
    fs::{self, OpenOptions},
    io::{self, Cursor, Read, Write},
    path::{Component, Path as FsPath},
};

use axum::body::Bytes;

use super::{bad, internal, ApiError};

pub(super) const MAX_UNPACKED: u64 = 128 * 1024 * 1024;
pub(super) const MAX_ENTRIES: usize = 5000;

pub(super) fn archive_declared_size(body: &Bytes) -> Result<u64, ApiError> {
    let mut archive =
        zip::ZipArchive::new(Cursor::new(body.clone())).map_err(|_| bad("invalid ZIP"))?;
    archive
        .validate_header_consistency()
        .map_err(|_| bad("inconsistent or duplicate ZIP entry metadata"))?;
    if archive.len() > MAX_ENTRIES {
        return Err(bad("too many ZIP entries"));
    }
    let mut total = 0u64;
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|_| bad("invalid ZIP entry"))?;
        total = total
            .checked_add(entry.size())
            .ok_or_else(|| bad("unpacked ZIP size overflow"))?;
        if total > MAX_UNPACKED {
            return Err(bad("unpacked ZIP exceeds limit"));
        }
    }
    Ok(total)
}

fn ensure_archive_dir(path: &FsPath) -> Result<(), ApiError> {
    match fs::create_dir_all(path) {
        Ok(()) => Ok(()),
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::AlreadyExists | io::ErrorKind::NotADirectory
            ) =>
        {
            Err(bad("conflicting ZIP paths"))
        }
        Err(err) => Err(internal(err)),
    }
}

pub(super) fn unpack(body: Bytes, target: &FsPath) -> Result<u64, ApiError> {
    unpack_with_limit(body, target, MAX_UNPACKED)
}

pub(super) fn unpack_with_limit(
    body: Bytes,
    target: &FsPath,
    max_unpacked: u64,
) -> Result<u64, ApiError> {
    let mut archive = zip::ZipArchive::new(Cursor::new(body)).map_err(|_| bad("invalid ZIP"))?;
    // This validates local/central header agreement, overlapping entries,
    // and rejects duplicate names in the central directory.
    archive
        .validate_header_consistency()
        .map_err(|_| bad("inconsistent or duplicate ZIP entry metadata"))?;
    if archive.len() > MAX_ENTRIES {
        return Err(bad("too many ZIP entries"));
    }
    let mut total = 0u64;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|_| bad("invalid ZIP entry"))?;
        let relative = entry
            .enclosed_name()
            .ok_or_else(|| bad("unsafe ZIP path"))?;
        if relative.as_os_str().is_empty()
            || relative
                .components()
                .any(|c| !matches!(c, Component::Normal(_)))
        {
            return Err(bad("unsafe ZIP path"));
        }
        if let Some(mode) = entry.unix_mode() {
            let kind = mode & 0o170000;
            if kind != 0 && kind != 0o100000 && kind != 0o040000 {
                return Err(bad("special files and symlinks are forbidden"));
            }
        }
        let path = target.join(relative);
        if entry.is_dir() {
            ensure_archive_dir(&path)?;
            continue;
        }
        let remaining = max_unpacked - total;
        if entry.size() > remaining {
            return Err(bad("unpacked ZIP exceeds limit"));
        }
        if let Some(parent) = path.parent() {
            ensure_archive_dir(parent)?;
        }
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|err| {
                if err.kind() == io::ErrorKind::AlreadyExists {
                    bad("duplicate ZIP path")
                } else {
                    internal(err)
                }
            })?;

        // Read ZIP data separately from disk writes so corrupt entry data/CRC
        // is reported as a client error rather than a storage failure.
        let extraction = (|| -> Result<u64, ApiError> {
            let mut written = 0u64;
            let mut buffer = [0u8; 16 * 1024];
            loop {
                let count = entry
                    .read(&mut buffer)
                    .map_err(|_| bad("invalid ZIP entry data"))?;
                if count == 0 {
                    break;
                }
                let count = count as u64;
                if count > remaining.saturating_sub(written) {
                    return Err(bad("unpacked ZIP exceeds limit"));
                }
                out.write_all(&buffer[..count as usize]).map_err(internal)?;
                written += count;
            }
            out.sync_all().map_err(internal)?;
            Ok(written)
        })();
        match extraction {
            Ok(written) => total += written,
            Err(error) => {
                drop(out);
                let _ = fs::remove_file(&path);
                return Err(error);
            }
        }
    }
    if !target.join("index.html").is_file() {
        return Err(bad("index.html must be at the root of the ZIP"));
    }
    Ok(total)
}
