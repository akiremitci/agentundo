// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: permissions.rs
// Author: Ahmet Kiremitci
// Description: Owner-only permission hardening for AgentUndo data paths

use std::path::Path;

use crate::error::StorageResult;
#[cfg(unix)]
use crate::error::StorageError;

/// Restricts a file or directory to the given Unix mode.
///
/// AgentUndo stores source-code snapshots and database files, so its data
/// directory must never be readable by other users. The mode is applied even to
/// pre-existing entries, because a directory created by an older build or by
/// hand may still have the default `0755` / `0644` permissions.
///
/// This is a no-op on platforms without Unix permission bits.
pub(crate) fn restrict_to_owner(path: &Path, mode: u32) -> StorageResult<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
            .map_err(|source| StorageError::io("restrict file permissions", source))?;
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restricts_a_created_file() {
        let temp = tempfile::tempdir().expect("temp dir");
        let path = temp.path().join("file");
        std::fs::write(&path, b"content").expect("write");

        restrict_to_owner(&path, 0o600).expect("restricts");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path)
                .expect("metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
    }
}
