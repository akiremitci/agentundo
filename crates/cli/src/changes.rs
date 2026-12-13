// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.
//
// File: changes.rs
// Author: Ahmet Kiremitci
// Description: Implementation of the `agentundo changes` command family

//! Change recording and recovery commands.
//!
//! Recording follows a revision chain per path: the `before` state of a new
//! record is the most recent recorded `after` state of the same project and
//! path, so undo always steps exactly one revision back. Recording, planning
//! and applying delegate to the storage repositories and the recovery engine;
//! this module only resolves the project and renders the results.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use agentundo_core::path::{normalize_relative, to_portable_string};
use agentundo_core::{
    ChangeSet, FileChange, FileState, Project, ProjectId, ProjectRepository, SessionId,
    SnapshotStore, Timestamp,
};
use agentundo_recovery::{
    ApplyOptions, ApplyOutcome, ApplyResult, ConflictOption, FileAction, FileActionType,
    FileApplyResult, RecoveryEngine, RecoveryStatusSummary, Selection, UndoPlan,
};
use agentundo_storage::project_lock;
use agentundo_storage::{RecoveryOperationRecord, Storage};

use crate::cli::{HistoryArgs, PlanScopeArgs, RecordArgs, RecoveryArgs, StatusArgs};
use crate::error::{CliError, CliResult};

/// Maximum number of change sets scanned when resolving recorded paths.
const HISTORY_SCAN_LIMIT: usize = 10_000;
/// Number of characters kept from a stored operation error message.
const ERROR_EXCERPT_LENGTH: usize = 60;
/// Maximum number of diff preview lines rendered per file in a plan.
const PREVIEW_LINE_LIMIT: usize = 40;

/// Records the current content of the selected files as one change set.
pub(crate) fn record(storage: &Storage, start_dir: &Path, args: &RecordArgs) -> CliResult<String> {
    let project = resolve_project(storage, start_dir)?;

    let targets = if args.all_changed {
        recorded_paths(storage, project.id)?
    } else {
        args.file
            .iter()
            .map(|path| project_relative(&project.root, start_dir, path))
            .collect::<CliResult<Vec<_>>>()?
    };

    if targets.is_empty() {
        return Err(CliError::command_failed(
            "nothing to record: no paths were selected. Pass --file <PATH> or --all-changed.",
        ));
    }

    let snapshots = storage.snapshots()?;
    let mut changes = Vec::new();
    let mut unchanged = Vec::new();

    for relative in &targets {
        let previous = previous_state(storage, project.id, relative)?;
        let after = match read_working_file(&project.root, relative)? {
            Some(file) => {
                let stored = snapshots.store_bytes(&file.bytes)?;
                let state = FileState::new(stored.hash, stored.size, file.executable);
                Some(match file.mode {
                    Some(mode) => state.with_mode(mode),
                    None => state,
                })
            }
            None => None,
        };

        if previous.is_none() && after.is_none() && !args.all_changed {
            return Err(CliError::command_failed(format!(
                "cannot record {}: the file does not exist and has no recorded revision",
                to_portable_string(relative)
            )));
        }
        // Changedness is decided from content, size and the executable bit - the
        // exact comparison this command has always used. The recorded
        // permission mode is deliberately excluded, so a pure `chmod` (and a
        // legacy revision whose mode was never stored) does not start producing
        // change sets or make a file look modified.
        if same_tracked_state(&previous, &after) {
            unchanged.push(to_portable_string(relative));
            continue;
        }

        match FileChange::from_states(relative, previous, after)? {
            Some(change) => changes.push(change),
            None => unchanged.push(to_portable_string(relative)),
        }
    }

    if changes.is_empty() {
        let mut message = format!(
            "nothing to record: {} path(s) were considered and all are unchanged since their last recorded revision",
            targets.len()
        );
        if !unchanged.is_empty() {
            let _ = write!(message, " ({})", unchanged.join(", "));
        }
        return Err(CliError::command_failed(message));
    }

    let now = Timestamp::now();
    let changes_repository = storage.changes();

    // A parent link and a task reference describe the session being created.
    // Reusing an existing session cannot rewrite them, so passing either with
    // `--session` is an error instead of being silently ignored.
    if args.session.is_some() && (args.parent_session.is_some() || args.task.is_some()) {
        return Err(CliError::command_failed(
            "--parent-session and --task describe a new session and cannot be combined with --session",
        ));
    }
    let parent_session = match args.parent_session {
        Some(id) => Some(SessionId::new(sql_id(id, "parent session")?)?),
        None => None,
    };

    let session = match args.session {
        Some(id) => SessionId::new(sql_id(id, "session")?)?,
        None => changes_repository.record_session_with_tracking(
            project.id,
            Some(&args.agent),
            None,
            parent_session,
            args.task.as_deref(),
            now,
        )?,
    };
    let source = args.source.as_str();
    let operation = changes_repository.record_operation_with_model(
        session,
        source,
        source,
        args.instruction.as_deref(),
        args.provider.as_deref(),
        args.model.as_deref(),
        now,
    )?;

    let change_set = ChangeSet::new(project.id, session, operation, now, changes.clone())?;
    let id = changes_repository.record_change_set(&change_set)?;

    let mut output = render_record(&project, id.get(), session, operation, &changes, &unchanged);

    // Report what was actually stored, not what the flags said: a reused
    // session may already carry a task or parent the caller did not pass.
    if let Some(tracking) = changes_repository.session_tracking(session)? {
        if let Some(task) = tracking.task_ref {
            let _ = writeln!(output, "  task: {task}");
        }
        if let Some(parent) = tracking.parent_session_id {
            let _ = writeln!(output, "  parent session: {}", parent.get());
        }
    }
    if let Some(model) = changes_repository.operation_model(operation)? {
        if let Some(provider) = model.provider {
            let _ = writeln!(output, "  provider: {provider}");
        }
        if let Some(model) = model.model {
            let _ = writeln!(output, "  model: {model}");
        }
    }

    Ok(output)
}

/// Plans and optionally applies an undo operation.
pub(crate) fn undo(storage: &Storage, start_dir: &Path, args: &RecoveryArgs) -> CliResult<String> {
    plan_and_apply(storage, start_dir, args, false)
}

/// Plans and optionally applies a redo operation.
pub(crate) fn redo(storage: &Storage, start_dir: &Path, args: &RecoveryArgs) -> CliResult<String> {
    plan_and_apply(storage, start_dir, args, true)
}

/// Lists the recovery operations of the project, newest first.
pub(crate) fn history(
    storage: &Storage,
    start_dir: &Path,
    args: &HistoryArgs,
) -> CliResult<String> {
    let project = resolve_project(storage, start_dir)?;
    let engine = RecoveryEngine::new(storage)?;

    // Filtering by agent happens after loading so that the limit applies to the
    // filtered list instead of silently dropping matching operations.
    let fetch_limit = if args.agent.is_some() {
        usize::MAX
    } else {
        args.limit
    };
    let mut operations = engine.history(project.id, fetch_limit)?;
    if let Some(agent) = &args.agent {
        operations.retain(|operation| scope_agent(&operation.scope_json).as_deref() == Some(agent));
        operations.truncate(args.limit);
    }

    Ok(render_history(&project, &operations))
}

/// Reports the recovery state of the project, optionally reconciling crashes.
pub(crate) fn status(storage: &Storage, start_dir: &Path, args: &StatusArgs) -> CliResult<String> {
    let project = resolve_project(storage, start_dir)?;
    let engine = RecoveryEngine::new(storage)?;

    let mut output = String::new();
    if args.recover {
        let recovered = engine.crash_recover(&project.root)?;
        if recovered.is_empty() {
            writeln!(
                output,
                "Crash recovery: no operation was left in the applying state."
            )
            .expect("writing to a string cannot fail");
        } else {
            writeln!(
                output,
                "Crash recovery: reconciled {} interrupted operation(s).",
                recovered.len()
            )
            .expect("writing to a string cannot fail");
            for operation in &recovered {
                let _ = writeln!(
                    output,
                    "  #{:<4} {:<4} {:<12} {}",
                    operation.id,
                    operation.kind.as_str(),
                    operation.status.as_str(),
                    excerpt(operation.error_message.as_deref().unwrap_or_default(), 80)
                );
            }
        }
        output.push('\n');
    }

    let summary = engine.status(project.id)?;
    output.push_str(&render_status(&project, &summary));
    Ok(output)
}

/// Plans a recovery operation and applies it when the caller confirmed it.
///
/// The confirmation is bound to the reviewed plan: the plan's fingerprint is
/// handed to the engine, so a plan that changed between planning and applying is
/// refused instead of silently applied.
fn plan_and_apply(
    storage: &Storage,
    start_dir: &Path,
    args: &RecoveryArgs,
    is_redo: bool,
) -> CliResult<String> {
    let project = resolve_project(storage, start_dir)?;
    let engine = RecoveryEngine::new(storage)?;
    let selection = build_selection(storage, project.id, &args.scope)?;

    let plan = if is_redo {
        engine.plan_redo(&selection, &project.root)?
    } else {
        engine.plan_undo(&selection, &project.root)?
    };

    // Reject an unusable per-file override before any file or journal row is
    // touched: it can only name a conflict the user actually reviewed.
    let overrides =
        conflict_overrides(&plan, &project.root, start_dir, &args.restore_anyway_paths)?;

    let mut output = render_plan(&plan);
    if args.dry_run {
        output.push_str("\nDry run: no files and no journal rows were changed.");
        return Ok(output);
    }
    if !args.yes {
        output.push_str("\nRe-run with --yes to apply this plan.");
        return Ok(output);
    }

    let options = ApplyOptions {
        allow_restore_anyway: args.allow_restore_anyway,
        overrides,
        expected_fingerprint: Some(plan.fingerprint.as_string()),
    };
    let outcome = if is_redo {
        engine.apply_redo(&plan, &project.root, options)?
    } else {
        engine.apply_undo(&plan, &project.root, options)?
    };

    let mut outcome_text = render_outcome(&outcome);
    let kept = blocking_files(&outcome);
    // `ApplyResult::Applied` only states that the batch was not rolled back: a
    // file kept at its current content is not a success, so anything left as a
    // conflict, failed, or skipped because of a conflict must fail the command.
    if outcome.result == ApplyResult::Applied && kept.is_empty() {
        return Ok(format!("{output}\n\n{outcome_text}"));
    }
    if !kept.is_empty() {
        outcome_text.push_str(&render_kept_guidance(&kept));
    }

    Err(CliError::command_failed(format!(
        "{output}\n\n{outcome_text}"
    )))
}

/// Maps the `--restore-anyway-path` values to per-file conflict resolutions.
///
/// Every requested path must be one of the conflicted paths of the reviewed
/// plan; anything else is a mistake (a typo, a path of a clean file, or a plan
/// without conflicts) that must never be widened into an overwrite.
fn conflict_overrides(
    plan: &UndoPlan,
    project_root: &Path,
    start_dir: &Path,
    requested: &[PathBuf],
) -> CliResult<BTreeMap<String, ConflictOption>> {
    let mut overrides = BTreeMap::new();
    for path in requested {
        let relative = project_relative(project_root, start_dir, path)?;
        let portable = to_portable_string(&relative);

        if !plan.has_conflict_for(&portable) {
            let conflicted = plan
                .conflicts
                .iter()
                .map(|conflict| conflict.path.clone())
                .collect::<Vec<_>>();
            let listed = if conflicted.is_empty() {
                "the plan has no conflicts".to_string()
            } else {
                format!("conflicted paths in this plan: {}", conflicted.join(", "))
            };
            return Err(CliError::command_failed(format!(
                "--restore-anyway-path {portable}: not one of the plan's conflicted paths ({listed}). \
                 Preview the plan to see which files conflict."
            )));
        }

        overrides.insert(portable, ConflictOption::RestoreAnyway);
    }
    Ok(overrides)
}

/// Returns the files that were not brought to their recorded state.
///
/// A plain skip (the file already matched the target) is not a failure. A skip
/// caused by a conflict is: the user asked for the recorded state and the file
/// was kept instead. Each entry is the path plus the reason reported by the
/// engine.
fn blocking_files(outcome: &ApplyOutcome) -> Vec<(String, String)> {
    let conflict_reason = |path: &str| {
        outcome
            .conflicts
            .iter()
            .find(|conflict| conflict.path == path)
            .map_or_else(
                || "the file does not match the recorded state".to_string(),
                |conflict| conflict.reason.clone(),
            )
    };

    outcome
        .file_results
        .iter()
        .filter_map(|(path, result)| match result {
            FileApplyResult::Conflict => Some((path.clone(), conflict_reason(path))),
            FileApplyResult::Failed => {
                Some((path.clone(), "the file operation failed".to_string()))
            }
            FileApplyResult::Skipped
                if outcome
                    .conflicts
                    .iter()
                    .any(|conflict| conflict.path == *path) =>
            {
                Some((path.clone(), conflict_reason(path)))
            }
            _ => None,
        })
        .collect()
}

/// Explains which files were kept and how the user can override that decision.
fn render_kept_guidance(kept: &[(String, String)]) -> String {
    let mut output = String::from("\n  kept at their current content (not at the recorded state):");
    for (path, reason) in kept {
        let _ = write!(output, "\n    {path}: {reason}");
    }
    output.push_str(
        "\n  override: --restore-anyway-path <PATH> restores one conflicted file, \
         --allow-restore-anyway restores every conflicted file.",
    );
    output.push_str(
        "\n  The current content of a restored file is stored as a safety snapshot first; \
         a conflicted delete is never performed and must be resolved manually.",
    );
    output
}

/// Resolves the registered project that contains `start_dir`.
fn resolve_project(storage: &Storage, start_dir: &Path) -> CliResult<Project> {
    let start = fs::canonicalize(start_dir)
        .map_err(|source| CliError::io("resolve current directory", source))?;
    let repository = storage.projects();

    for ancestor in start.ancestors() {
        if let Some(project) = repository.find_by_root(ancestor)? {
            return Ok(project);
        }
    }

    Err(CliError::command_failed(format!(
        "no AgentUndo project is registered for {} or any parent directory.\n\
         Run `agentundo init` in the project root first.",
        start.display()
    )))
}

/// Converts a user-supplied path into a normalized project-relative path.
fn project_relative(project_root: &Path, start_dir: &Path, requested: &Path) -> CliResult<PathBuf> {
    let relative = if requested.is_absolute() {
        requested
            .strip_prefix(project_root)
            .map_err(|_| {
                CliError::command_failed(format!(
                    "{} is outside the project root {}",
                    requested.display(),
                    project_root.display()
                ))
            })?
            .to_path_buf()
    } else {
        let start = fs::canonicalize(start_dir)
            .map_err(|source| CliError::io("resolve current directory", source))?;
        let base = start
            .strip_prefix(project_root)
            .unwrap_or_else(|_| Path::new(""));
        base.join(requested)
    };

    Ok(normalize_relative(&relative)?)
}

/// Returns every path that has a recorded revision in the project.
fn recorded_paths(storage: &Storage, project_id: ProjectId) -> CliResult<Vec<PathBuf>> {
    let change_sets = storage
        .changes()
        .change_sets_for_project(project_id, HISTORY_SCAN_LIMIT)?;

    let mut paths = BTreeSet::new();
    for change_set in &change_sets {
        for change in change_set.changes() {
            paths.insert(to_portable_string(change.path()));
        }
    }

    Ok(paths.into_iter().map(PathBuf::from).collect())
}

/// Returns the `after` state of the newest recorded revision of a path.
fn previous_state(
    storage: &Storage,
    project_id: ProjectId,
    relative: &Path,
) -> CliResult<Option<FileState>> {
    let portable = to_portable_string(relative);
    let change_sets = storage
        .changes()
        .change_sets_for_file(project_id, relative, 1)?;

    for change_set in &change_sets {
        for change in change_set.changes() {
            if to_portable_string(change.path()) == portable {
                return Ok(change.after().cloned());
            }
        }
    }

    Ok(None)
}

/// A working-tree file as observed by `record`.
struct WorkingFile {
    bytes: Vec<u8>,
    executable: bool,
    /// Permission bits (`0..=0o7777`); `None` off Unix.
    mode: Option<u32>,
}

/// Reads a working-tree file and its executable bit, when it exists.
///
/// Every component from the project root down to the leaf is inspected with
/// `symlink_metadata`, mirroring the recovery engine's path inspection: a
/// symlinked ancestor could otherwise make `record` read content from outside
/// the project that a later apply would refuse to write.
fn read_working_file(project_root: &Path, relative: &Path) -> CliResult<Option<WorkingFile>> {
    let Some((absolute, metadata)) = inspect_working_path(project_root, relative)? else {
        return Ok(None);
    };

    let executable = is_executable(&metadata);
    let mode = file_mode(&metadata);
    let bytes =
        fs::read(&absolute).map_err(|source| CliError::io("read working-tree file", source))?;
    Ok(Some(WorkingFile {
        bytes,
        executable,
        mode,
    }))
}

/// Returns whether two observations describe the same tracked state.
///
/// The comparison is content hash, size and executable bit - exactly what
/// `record` compared before permission modes were persisted. The mode is left
/// out on purpose: recovering the full mode is a later phase's concern, and
/// making it part of changedness would turn every `chmod`, and every legacy
/// revision recorded without a mode, into a spurious change set.
fn same_tracked_state(before: &Option<FileState>, after: &Option<FileState>) -> bool {
    match (before, after) {
        (None, None) => true,
        (Some(before), Some(after)) => {
            before.hash == after.hash
                && before.size == after.size
                && before.executable == after.executable
        }
        (Some(_), None) | (None, Some(_)) => false,
    }
}

/// Validates the whole path chain and returns the resolved file and metadata.
///
/// Returns `Ok(None)` when the path does not exist. A symbolic link anywhere in
/// the chain, from the project root to the leaf, is rejected: the caller must
/// never follow a link out of the project. The final path is canonicalized and
/// must stay inside the project root, which catches links created between the
/// component walk and the read.
fn inspect_working_path(
    project_root: &Path,
    relative: &Path,
) -> CliResult<Option<(PathBuf, fs::Metadata)>> {
    let root = fs::canonicalize(project_root)
        .map_err(|source| CliError::io("resolve project root", source))?;

    let components: Vec<&std::ffi::OsStr> = relative.iter().collect();
    if components.is_empty() {
        return Err(CliError::command_failed(
            "cannot record an empty path".to_string(),
        ));
    }

    let mut current = root.clone();
    for (index, component) in components.iter().enumerate() {
        current.push(component);
        let is_last = index + 1 == components.len();

        let metadata = match fs::symlink_metadata(&current) {
            Ok(metadata) => metadata,
            // A missing trailing component means a not-yet-created file.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            // A non-directory ancestor makes the path impossible to exist.
            Err(error) if error.kind() == std::io::ErrorKind::NotADirectory => return Ok(None),
            Err(source) => return Err(CliError::io("inspect working-tree path", source)),
        };

        if metadata.file_type().is_symlink() {
            return Err(symlink_error(relative));
        }
        if !is_last && !metadata.is_dir() {
            return Ok(None);
        }
        if is_last && !metadata.is_file() {
            return Err(CliError::command_failed(format!(
                "cannot record {}: only regular files are tracked",
                to_portable_string(relative)
            )));
        }
    }

    let resolved = fs::canonicalize(&current)
        .map_err(|source| CliError::io("resolve working-tree path", source))?;
    if !resolved.starts_with(&root) {
        return Err(CliError::command_failed(format!(
            "cannot record {}: the path resolves outside the project root",
            to_portable_string(relative)
        )));
    }

    let metadata = fs::symlink_metadata(&resolved)
        .map_err(|source| CliError::io("inspect working-tree file", source))?;
    Ok(Some((resolved, metadata)))
}

/// Error reported whenever a symbolic link is found in a recorded path.
fn symlink_error(relative: &Path) -> CliError {
    CliError::command_failed(format!(
        "cannot record {}: the path contains a symbolic link and is not recorded",
        to_portable_string(relative)
    ))
}

#[cfg(unix)]
fn is_executable(metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_metadata: &fs::Metadata) -> bool {
    false
}

/// Returns the Unix permission bits of a file, masked to `0..=0o7777`.
///
/// Only the permission, setuid, setgid and sticky bits are kept: file-type bits
/// and platform flags are not part of a file state and must never be restored.
#[cfg(unix)]
fn file_mode(metadata: &fs::Metadata) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    Some(metadata.permissions().mode() & 0o7777)
}

#[cfg(not(unix))]
fn file_mode(_metadata: &fs::Metadata) -> Option<u32> {
    None
}

/// Builds the recovery selection from the scope flags.
fn build_selection(
    storage: &Storage,
    project_id: ProjectId,
    scope: &PlanScopeArgs,
) -> CliResult<Selection> {
    if let Some(name) = &scope.agent {
        return Ok(Selection::Agent { name: name.clone() });
    }
    if let Some(id) = scope.session {
        return Ok(Selection::Session { id });
    }
    if let Some(path) = &scope.file {
        return Ok(Selection::File {
            path: to_portable_string(&normalize_relative(path)?),
        });
    }
    if let Some(id) = scope.operation {
        return Ok(Selection::Operation { id });
    }

    match storage.changes().latest_change_set_id(project_id)? {
        Some(id) => Ok(Selection::ChangeSet {
            id: u64::try_from(id.get())
                .map_err(|_| CliError::command_failed("stored change set id is out of range"))?,
        }),
        None => Err(CliError::command_failed(
            "no change sets are recorded for this project; run `agentundo changes record` first",
        )),
    }
}

/// Renders the recorded change set summary.
fn render_record(
    project: &Project,
    change_set: i64,
    session: SessionId,
    operation: agentundo_core::OperationId,
    changes: &[FileChange],
    unchanged: &[String],
) -> String {
    let mut output = String::new();
    let _ = writeln!(output, "Recorded change set {change_set}.");
    let _ = writeln!(
        output,
        "  project: {} ({})",
        project.id,
        project.root.display()
    );
    let _ = writeln!(output, "  session: {}", session.get());
    let _ = writeln!(output, "  operation: {}", operation.get());

    let mut created = 0;
    let mut modified = 0;
    let mut deleted = 0;
    let mut details = String::new();
    for change in changes {
        match change.kind() {
            agentundo_core::ChangeKind::Created => created += 1,
            agentundo_core::ChangeKind::Modified => modified += 1,
            agentundo_core::ChangeKind::Deleted => deleted += 1,
        }
        let before = change.before().map_or_else(
            || "(absent)".to_string(),
            |state| state.hash.short(8).to_string(),
        );
        let after = change.after().map_or_else(
            || "(absent)".to_string(),
            |state| state.hash.short(8).to_string(),
        );
        let _ = writeln!(
            details,
            "    {:<8} {}: {before} -> {after}",
            change.kind().as_str(),
            to_portable_string(change.path())
        );
    }

    let _ = writeln!(
        output,
        "  files: {created} created, {modified} modified, {deleted} deleted, {} unchanged",
        unchanged.len()
    );
    output.push_str(details.trim_end_matches('\n'));
    if !unchanged.is_empty() {
        let _ = writeln!(output, "\n  unchanged: {}", unchanged.join(", "));
    }
    output.trim_end_matches('\n').to_string()
}

/// Renders a dry-run plan.
fn render_plan(plan: &UndoPlan) -> String {
    let mut output = String::new();
    output.push_str(&plan.summary);
    let _ = write!(
        output,
        "\n  scope: {}\n  change sets: {}\n  fingerprint: {}",
        describe_selection(&plan.selection),
        if plan.change_set_ids.is_empty() {
            "-".to_string()
        } else {
            plan.change_set_ids
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        },
        plan.fingerprint.as_string()
    );

    if plan.file_actions.is_empty() {
        output.push_str("\n  files: (none)");
    } else {
        output.push_str("\n  files:");
        for (path, action) in &plan.file_actions {
            let marker = if action.is_idempotent {
                " [already at target]"
            } else if action.has_conflict {
                " [conflict]"
            } else {
                ""
            };
            let _ = write!(
                output,
                "\n    {} {path}{}{marker}",
                action.action.as_str(),
                render_mode_marker(action)
            );
            if !action.diff_preview.trim().is_empty() {
                let mut lines = action.diff_preview.lines();
                for line in lines.by_ref().take(PREVIEW_LINE_LIMIT) {
                    let _ = write!(output, "\n        {line}");
                }
                let remaining = lines.count();
                if remaining > 0 {
                    let _ = write!(output, "\n        ... ({remaining} more line(s))");
                }
            }
        }
    }

    if !plan.conflicts.is_empty() {
        output.push_str("\n  conflicts:");
        for conflict in &plan.conflicts {
            let _ = write!(
                output,
                "\n    {}: {}\n      options: {}",
                conflict.path,
                conflict.reason,
                conflict
                    .options
                    .iter()
                    .map(|option| conflict_option_label(*option))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
    }

    output
}

/// Renders the permission marker shown on a planned file line.
///
/// Only restore-type actions carry bits: a delete removes the file and a
/// `keep_current` row is not written. An idempotent row ("already at target")
/// is skipped by the apply step before any file is written or any mode is
/// applied, so it must not advertise bits either; the same `is_idempotent`
/// signal that produces the `[already at target]` marker gates this one, which
/// keeps the approval surface honest. The displayed value is the effective one,
/// so the setuid, setgid and sticky bits are masked away exactly like the apply
/// step does; the user approves the bits that will really be applied. A legacy
/// action has no recorded bits (an existing file keeps its current bits, an
/// absent one gets a private default), so no number is invented for it.
fn render_mode_marker(action: &FileAction) -> String {
    if action.is_idempotent {
        return String::new();
    }

    match action.action {
        FileActionType::Restore | FileActionType::RestoreAnyway => match action.target_mode {
            Some(mode) => format!(" [mode {:04o}]", mode & 0o777),
            None => " [mode legacy: not recorded]".to_string(),
        },
        FileActionType::Delete | FileActionType::KeepCurrent => String::new(),
    }
}

/// Renders the outcome of an applied plan.
fn render_outcome(outcome: &ApplyOutcome) -> String {
    let mut output = String::new();
    let _ = write!(output, "result: {}", outcome.result);
    let _ = write!(output, "\n  {}", outcome.message);
    if let Some(id) = outcome.operation_id {
        let _ = write!(output, "\n  operation: {id}");
    }

    if !outcome.file_results.is_empty() {
        output.push_str("\n  files:");
        for (path, result) in &outcome.file_results {
            let _ = write!(output, "\n    {:<8} {path}", file_result_label(*result));
        }
    }

    if !outcome.safety_snapshots.is_empty() {
        output.push_str("\n  safety snapshots:");
        for (path, hash) in &outcome.safety_snapshots {
            let short = &hash[..hash.len().min(8)];
            let _ = write!(output, "\n    {path}: {short}");
        }
    }

    if !outcome.conflicts.is_empty() {
        output.push_str("\n  conflicts:");
        for conflict in &outcome.conflicts {
            let _ = write!(output, "\n    {}: {}", conflict.path, conflict.reason);
        }
    }

    output
}

/// Renders the history table.
fn render_history(project: &Project, operations: &[RecoveryOperationRecord]) -> String {
    if operations.is_empty() {
        return format!(
            "No recovery operations recorded for project {} ({}).",
            project.id,
            project.root.display()
        );
    }

    let id_width = column_width(
        operations
            .iter()
            .map(|operation| operation.id.to_string().len()),
        2,
    );
    let mut output = String::new();
    let _ = writeln!(
        output,
        "{:<id_width$}  {:<4}  {:<11}  {:>5}  {:<20}  {:<20}  ERROR",
        "ID", "KIND", "STATUS", "FILES", "CREATED", "FINISHED"
    );
    for operation in operations {
        let _ = writeln!(
            output,
            "{:<id_width$}  {:<4}  {:<11}  {:>5}  {:<20}  {:<20}  {}",
            operation.id,
            operation.kind.as_str(),
            operation.status.as_str(),
            operation.file_actions.len(),
            operation.created_at.to_rfc3339(),
            operation
                .finished_at
                .map_or_else(|| "-".to_string(), Timestamp::to_rfc3339),
            excerpt(
                operation.error_message.as_deref().unwrap_or_default(),
                ERROR_EXCERPT_LENGTH
            )
        );
    }

    output.trim_end().to_string()
}

/// Renders the recovery status summary.
fn render_status(project: &Project, summary: &RecoveryStatusSummary) -> String {
    let mut output = String::new();
    let _ = writeln!(
        output,
        "Project {} ({})",
        project.id,
        project.root.display()
    );
    let _ = writeln!(output, "  operations: {} total", summary.total());
    let _ = writeln!(output, "    planned      {}", summary.planned);
    let _ = writeln!(output, "    applying     {}", summary.applying);
    let _ = writeln!(output, "    applied      {}", summary.applied);
    let _ = writeln!(output, "    failed       {}", summary.failed);
    let _ = writeln!(output, "    rolled_back  {}", summary.rolled_back);

    match &summary.latest {
        Some(operation) => {
            let _ = writeln!(
                output,
                "  latest: #{} {} {} ({})",
                operation.id,
                operation.kind.as_str(),
                operation.status.as_str(),
                operation.created_at.to_rfc3339()
            );
        }
        None => output.push_str("  latest: none\n"),
    }

    write_project_lock(&mut output, &project.root);

    output
}

/// Appends the project lock state line.
///
/// A malformed or unreadable lock file is reported as an unknown state instead
/// of failing the whole status command; the lock file is diagnostic here, not
/// something this command owns. The liveness suffix comes from the same stale
/// rule `acquire` uses, so "will be taken over" here always means exactly that.
fn write_project_lock(output: &mut String, project_root: &Path) {
    match project_lock::inspect(project_root) {
        Ok(None) => output.push_str("  project lock: not held"),
        Ok(Some(holder)) if holder.owns_lock_by_this_process => {
            let _ = write!(
                output,
                "  project lock: held by this process {}",
                lock_liveness_label(&holder)
            );
        }
        Ok(Some(holder)) => {
            let _ = write!(
                output,
                "  project lock: held by pid {} for {}s {}",
                holder.pid,
                holder.age.as_secs(),
                lock_liveness_label(&holder)
            );
        }
        Err(error) => {
            let _ = write!(output, "  project lock: state unknown ({error})");
        }
    }
    output.push('\n');
}

/// Describes whether the reported lock holder still holds the project.
///
/// A provably dead owner, and an unprobeable owner older than the stale
/// timeout, are locks the next apply will take over, so the report says so
/// instead of presenting them exactly like a live lock.
fn lock_liveness_label(holder: &project_lock::LockHolderInfo) -> &'static str {
    use project_lock::LockLiveness;
    match holder.liveness {
        LockLiveness::Dead => "(stale, will be taken over on the next apply)",
        LockLiveness::Alive => "(alive)",
        LockLiveness::Unknown if holder.stale => {
            "(state unknown, stale after the timeout; will be taken over on the next apply)"
        }
        LockLiveness::Unknown => "(state unknown)",
    }
}

fn describe_selection(selection: &Selection) -> String {
    match selection {
        Selection::Agent { name } => format!("agent={name}"),
        Selection::Session { id } => format!("session={id}"),
        Selection::File { path } => format!("file={path}"),
        Selection::Operation { id } => format!("operation={id}"),
        Selection::ChangeSet { id } => format!("change set={id}"),
        Selection::SessionTree { root_session_id } => {
            format!("session tree={root_session_id}")
        }
        Selection::Task { task_ref } => format!("task={task_ref}"),
        // Every newer scope reports its stable kind; the detailed identity is
        // already in the journal's `scope_json`.
        other => format!("{} scope", other.kind()),
    }
}

fn conflict_option_label(option: agentundo_recovery::ConflictOption) -> &'static str {
    use agentundo_recovery::ConflictOption;
    match option {
        ConflictOption::KeepCurrent => "keep-current",
        ConflictOption::RestoreAnyway => "restore-anyway",
        ConflictOption::Abort => "abort",
    }
}

fn file_result_label(result: FileApplyResult) -> &'static str {
    match result {
        FileApplyResult::Applied => "applied",
        FileApplyResult::Skipped => "skipped",
        FileApplyResult::Conflict => "conflict",
        FileApplyResult::Failed => "failed",
    }
}

/// Returns the agent name of an agent-scoped journal operation.
fn scope_agent(scope_json: &str) -> Option<String> {
    match serde_json::from_str::<Selection>(scope_json) {
        Ok(Selection::Agent { name }) => Some(name),
        _ => None,
    }
}

fn excerpt(text: &str, limit: usize) -> String {
    let first = text.lines().next().unwrap_or_default().trim();
    if first.chars().count() <= limit {
        return first.to_string();
    }
    let mut truncated: String = first.chars().take(limit.saturating_sub(1)).collect();
    truncated.push('…');
    truncated
}

fn column_width(lengths: impl Iterator<Item = usize>, minimum: usize) -> usize {
    lengths.max().unwrap_or(minimum).max(minimum)
}

fn sql_id(value: u64, label: &str) -> CliResult<i64> {
    i64::try_from(value)
        .map_err(|_| CliError::command_failed(format!("{label} id is out of range: {value}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::OperationSource;
    use agentundo_storage::{
        DataPaths, NewFileAction, NewRecoveryOperation, RecoveryFileActionKind,
        RecoveryOperationKind,
    };

    struct Fixture {
        _temp: tempfile::TempDir,
        root: PathBuf,
        storage: Storage,
    }

    impl Fixture {
        fn new() -> Self {
            let temp = tempfile::tempdir().expect("temp dir");
            let root = temp.path().join("project");
            fs::create_dir_all(root.join("src")).expect("project directory");
            let paths = DataPaths::from_root(temp.path().join("data")).expect("data paths");
            let storage = Storage::open(paths).expect("opens storage");
            storage
                .projects()
                .register(&root, None)
                .expect("registers project");
            Self {
                _temp: temp,
                root,
                storage,
            }
        }

        fn project(&self) -> Project {
            resolve_project(&self.storage, &self.root).expect("project resolves")
        }

        fn write(&self, relative: &str, content: &str) {
            let path = self.root.join(relative);
            fs::create_dir_all(path.parent().expect("parent")).expect("creates parent");
            fs::write(path, content).expect("writes file");
        }

        fn read(&self, relative: &str) -> String {
            fs::read_to_string(self.root.join(relative)).expect("reads file")
        }

        fn exists(&self, relative: &str) -> bool {
            self.root.join(relative).exists()
        }

        #[cfg(unix)]
        fn chmod(&self, relative: &str, mode: u32) {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(self.root.join(relative), fs::Permissions::from_mode(mode))
                .expect("sets permissions");
        }

        #[cfg(unix)]
        fn mode(&self, relative: &str) -> u32 {
            use std::os::unix::fs::PermissionsExt;
            fs::metadata(self.root.join(relative))
                .expect("metadata")
                .permissions()
                .mode()
                & 0o7777
        }

        /// Loads the recorded change set that touched `relative` most recently.
        fn recorded_change(&self, relative: &str) -> FileChange {
            let sets = self
                .storage
                .changes()
                .change_sets_for_project(self.project().id, 100)
                .expect("lists change sets");
            sets.iter()
                .flat_map(|set| set.changes())
                .find(|change| change.path() == Path::new(relative))
                .cloned()
                .unwrap_or_else(|| panic!("{relative} has no recorded change"))
        }

        fn journal_len(&self) -> usize {
            self.storage
                .recovery_journal()
                .list_recent_operations(self.project().id, 100)
                .expect("lists operations")
                .len()
        }

        fn change_sets(&self) -> usize {
            self.storage
                .changes()
                .change_sets_for_project(self.project().id, 100)
                .expect("lists change sets")
                .len()
        }
    }

    fn record_args(agent: &str, files: &[&str]) -> RecordArgs {
        RecordArgs {
            agent: agent.to_string(),
            session: None,
            file: files.iter().map(PathBuf::from).collect(),
            all_changed: false,
            source: OperationSource::Agent,
            instruction: None,
            provider: None,
            model: None,
            task: None,
            parent_session: None,
        }
    }

    fn all_changed_args(agent: &str) -> RecordArgs {
        RecordArgs {
            all_changed: true,
            ..record_args(agent, &[])
        }
    }

    fn recovery_args(scope: PlanScopeArgs) -> RecoveryArgs {
        RecoveryArgs {
            scope,
            dry_run: false,
            allow_restore_anyway: false,
            restore_anyway_paths: Vec::new(),
            yes: true,
        }
    }

    fn no_scope() -> PlanScopeArgs {
        PlanScopeArgs {
            agent: None,
            session: None,
            file: None,
            operation: None,
        }
    }

    /// Extracts the recorded operation id from a `record` output.
    fn operation_id(output: &str) -> u64 {
        let line = output
            .lines()
            .find(|line| line.trim_start().starts_with("operation:"))
            .expect("output lists the operation id");
        line.split(':')
            .nth(1)
            .expect("id follows the label")
            .trim()
            .parse()
            .expect("operation id is numeric")
    }

    #[test]
    fn record_then_undo_then_redo_restores_exact_bytes() {
        let fixture = Fixture::new();
        fixture.write("src/a.rs", "alpha\n");
        let error = record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/a.rs", "src/b.rs"]),
        )
        .expect_err("src/b.rs does not exist yet");
        assert!(error.to_string().contains("does not exist"), "{error}");

        fixture.write("src/b.rs", "beta\n");
        let output = record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/a.rs", "src/b.rs"]),
        )
        .expect("records both files");
        assert!(output.contains("Recorded change set 1."));
        assert!(output.contains("2 created"), "{output}");
        assert_eq!(fixture.change_sets(), 1);

        // A dry run must not change files or journal rows.
        let mut dry = recovery_args(no_scope());
        dry.dry_run = true;
        let plan = undo(&fixture.storage, &fixture.root, &dry).expect("plans");
        assert!(plan.contains("Dry run"));
        assert!(plan.contains("delete"));
        assert_eq!(fixture.read("src/a.rs"), "alpha\n");
        assert_eq!(fixture.journal_len(), 0);

        // Without --yes nothing is applied.
        let mut unconfirmed = recovery_args(no_scope());
        unconfirmed.yes = false;
        let output = undo(&fixture.storage, &fixture.root, &unconfirmed).expect("plans only");
        assert!(output.contains("Re-run with --yes"));
        assert_eq!(fixture.read("src/a.rs"), "alpha\n");
        assert_eq!(fixture.journal_len(), 0);

        let output = undo(&fixture.storage, &fixture.root, &recovery_args(no_scope()))
            .expect("applies undo");
        assert!(output.contains("result: applied"), "{output}");
        assert!(!fixture.exists("src/a.rs"));
        assert!(!fixture.exists("src/b.rs"));
        assert_eq!(fixture.journal_len(), 1);

        let output = redo(&fixture.storage, &fixture.root, &recovery_args(no_scope()))
            .expect("applies redo");
        assert!(output.contains("result: applied"), "{output}");
        assert_eq!(fixture.read("src/a.rs"), "alpha\n");
        assert_eq!(fixture.read("src/b.rs"), "beta\n");
        assert_eq!(fixture.journal_len(), 2);
    }

    #[test]
    fn undo_restores_the_previous_revision_only() {
        let fixture = Fixture::new();
        fixture.write("src/a.rs", "v1\n");
        let created = record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/a.rs"]),
        )
        .expect("records creation");
        fixture.write("src/a.rs", "v2\n");
        let modified = record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/a.rs"]),
        )
        .expect("records modification");
        assert!(modified.contains("1 modified"), "{modified}");

        // Undoing only the modification restores the previous revision.
        let scope = PlanScopeArgs {
            operation: Some(operation_id(&modified)),
            ..no_scope()
        };
        undo(&fixture.storage, &fixture.root, &recovery_args(scope))
            .expect("undoes the modification");
        assert_eq!(fixture.read("src/a.rs"), "v1\n");

        // Undoing the creation removes the file.
        let scope = PlanScopeArgs {
            operation: Some(operation_id(&created)),
            ..no_scope()
        };
        undo(&fixture.storage, &fixture.root, &recovery_args(scope)).expect("undoes the creation");
        assert!(!fixture.exists("src/a.rs"));
    }

    #[test]
    fn record_detects_a_deleted_file_and_undo_restores_it() {
        let fixture = Fixture::new();
        fixture.write("src/a.rs", "alpha\n");
        record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/a.rs"]),
        )
        .expect("records creation");

        fs::remove_file(fixture.root.join("src/a.rs")).expect("deletes file");
        let output = record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/a.rs"]),
        )
        .expect("records deletion");
        assert!(output.contains("1 deleted"), "{output}");

        undo(&fixture.storage, &fixture.root, &recovery_args(no_scope()))
            .expect("undoes the deletion");
        assert_eq!(fixture.read("src/a.rs"), "alpha\n");
    }

    #[test]
    fn record_refuses_when_nothing_changed() {
        let fixture = Fixture::new();
        fixture.write("src/a.rs", "alpha\n");
        record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/a.rs"]),
        )
        .expect("first record");

        let error = record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/a.rs"]),
        )
        .expect_err("nothing changed");
        assert!(error.to_string().contains("nothing to record"), "{error}");
        assert_eq!(fixture.change_sets(), 1);
    }

    #[test]
    fn record_all_changed_only_considers_recorded_paths() {
        let fixture = Fixture::new();
        fixture.write("src/a.rs", "alpha\n");
        record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/a.rs"]),
        )
        .expect("records a.rs");

        fixture.write("src/a.rs", "alpha v2\n");
        fixture.write("src/untracked.rs", "new file\n");
        let output = record(&fixture.storage, &fixture.root, &all_changed_args("codex"))
            .expect("records the changed subset");
        assert!(output.contains("1 modified"), "{output}");
        assert!(!output.contains("untracked.rs"), "{output}");
        assert_eq!(fixture.change_sets(), 2);
    }

    #[test]
    fn undo_reports_a_conflict_and_leaves_the_file_untouched() {
        let fixture = Fixture::new();
        fixture.write("src/a.rs", "v1\n");
        record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/a.rs"]),
        )
        .expect("records creation");
        fixture.write("src/a.rs", "v2\n");
        record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/a.rs"]),
        )
        .expect("records modification");

        // Undoing the modification restores `v1`; the file no longer matches the
        // recorded `v2` state, so it is a conflict.
        fixture.write("src/a.rs", "edited outside agentundo\n");
        let error = undo(&fixture.storage, &fixture.root, &recovery_args(no_scope()))
            .expect_err("a kept conflict must fail the command");
        let message = error.to_string();
        // The engine applies what it can and skips the conflicted file; the CLI
        // must still report the conflict honestly and exit non-zero.
        assert!(message.contains("result: applied"), "{message}");
        assert!(message.contains("skipped"), "{message}");
        assert!(message.contains("src/a.rs"), "{message}");
        assert!(message.contains("--restore-anyway-path"), "{message}");
        assert!(message.contains("--allow-restore-anyway"), "{message}");
        assert_eq!(fixture.read("src/a.rs"), "edited outside agentundo\n");
        // Nothing was actionable, so no journal operation was created.
        assert_eq!(fixture.journal_len(), 0);

        // The explicit global override restores despite the conflict.
        let mut override_args = recovery_args(no_scope());
        override_args.allow_restore_anyway = true;
        let output =
            undo(&fixture.storage, &fixture.root, &override_args).expect("restores anyway");
        assert!(output.contains("safety snapshots"), "{output}");
        assert_eq!(fixture.read("src/a.rs"), "v1\n");
        assert_eq!(fixture.journal_len(), 1);
    }

    #[test]
    fn undo_applies_clean_files_and_keeps_only_the_conflicted_file() {
        let fixture = Fixture::new();
        fixture.write("src/a.rs", "a1\n");
        fixture.write("src/b.rs", "b1\n");
        record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/a.rs", "src/b.rs"]),
        )
        .expect("records creation");
        fixture.write("src/a.rs", "a2\n");
        fixture.write("src/b.rs", "b2\n");
        record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/a.rs", "src/b.rs"]),
        )
        .expect("records modification");

        // Only b.rs was edited outside AgentUndo.
        fixture.write("src/b.rs", "edited outside agentundo\n");
        let error = undo(&fixture.storage, &fixture.root, &recovery_args(no_scope()))
            .expect_err("the conflicted file must fail the command");
        let message = error.to_string();
        assert!(message.contains("result: applied"), "{message}");
        assert!(message.contains("applied 1 file action(s)"), "{message}");
        assert!(message.contains("1 skipped"), "{message}");
        assert_eq!(fixture.read("src/a.rs"), "a1\n");
        assert_eq!(fixture.read("src/b.rs"), "edited outside agentundo\n");
        assert_eq!(fixture.journal_len(), 1);

        // A path that is not conflicted is rejected before anything is applied.
        let mut invalid = recovery_args(no_scope());
        invalid.restore_anyway_paths = vec![PathBuf::from("src/a.rs")];
        let error = undo(&fixture.storage, &fixture.root, &invalid)
            .expect_err("a clean path cannot be overridden");
        assert!(
            error
                .to_string()
                .contains("not one of the plan's conflicted paths"),
            "{error}"
        );
        assert_eq!(fixture.read("src/b.rs"), "edited outside agentundo\n");
        assert_eq!(fixture.journal_len(), 1);

        // The per-file override restores only the conflicted file. a.rs is
        // already at its target state, so its skip stays a success.
        let mut per_file = recovery_args(no_scope());
        per_file.restore_anyway_paths = vec![PathBuf::from("src/b.rs")];
        let output = undo(&fixture.storage, &fixture.root, &per_file).expect("restores b.rs");
        assert!(output.contains("result: applied"), "{output}");
        assert!(output.contains("safety snapshots"), "{output}");
        assert!(output.contains("src/b.rs"), "{output}");
        assert_eq!(fixture.read("src/a.rs"), "a1\n");
        assert_eq!(fixture.read("src/b.rs"), "b1\n");
        assert_eq!(fixture.journal_len(), 2);
    }

    #[test]
    fn restore_anyway_never_deletes_an_edited_file() {
        let fixture = Fixture::new();
        fixture.write("src/a.rs", "recorded\n");
        record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/a.rs"]),
        )
        .expect("records creation");

        // Undoing the creation would delete the file, but its content was edited
        // outside AgentUndo: deleting it is not recoverable, so it is kept.
        fixture.write("src/a.rs", "edited outside agentundo\n");
        let mut override_args = recovery_args(no_scope());
        override_args.allow_restore_anyway = true;
        let error = undo(&fixture.storage, &fixture.root, &override_args)
            .expect_err("a conflict-caused skip must fail the command");
        let message = error.to_string();
        assert!(message.contains("not deleted"), "{message}");
        assert!(message.contains("src/a.rs"), "{message}");

        let mut per_file = recovery_args(no_scope());
        per_file.restore_anyway_paths = vec![PathBuf::from("src/a.rs")];
        let error = undo(&fixture.storage, &fixture.root, &per_file)
            .expect_err("a conflicted delete is never carried out");
        assert!(error.to_string().contains("not deleted"), "{error}");
        assert_eq!(fixture.read("src/a.rs"), "edited outside agentundo\n");
    }

    #[test]
    fn status_recover_reports_a_locked_project_as_an_error() {
        let fixture = Fixture::new();
        let held = agentundo_storage::ProjectLock::acquire(&fixture.root).expect("locks");

        let error = status(
            &fixture.storage,
            &fixture.root,
            &StatusArgs { recover: true },
        )
        .expect_err("crash recovery must refuse a locked project");
        let message = error.to_string();
        assert!(message.contains("project is locked"), "{message}");
        assert!(message.contains("retry after it finishes"), "{message}");

        drop(held);
    }

    #[test]
    fn undo_uses_the_selected_scope() {
        let fixture = Fixture::new();
        fixture.write("src/a.rs", "alpha\n");
        record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/a.rs"]),
        )
        .expect("records a.rs");
        fixture.write("src/b.rs", "beta\n");
        record(
            &fixture.storage,
            &fixture.root,
            &record_args("claude", &["src/b.rs"]),
        )
        .expect("records b.rs");

        let scope = PlanScopeArgs {
            agent: Some("codex".to_string()),
            ..no_scope()
        };
        undo(&fixture.storage, &fixture.root, &recovery_args(scope))
            .expect("undoes the agent scope");
        assert!(!fixture.exists("src/a.rs"));
        assert!(fixture.exists("src/b.rs"));

        let scope = PlanScopeArgs {
            file: Some(PathBuf::from("src/b.rs")),
            ..no_scope()
        };
        undo(&fixture.storage, &fixture.root, &recovery_args(scope))
            .expect("undoes the file scope");
        assert!(!fixture.exists("src/b.rs"));
    }

    #[test]
    fn history_lists_operations_newest_first() {
        let fixture = Fixture::new();
        fixture.write("src/a.rs", "alpha\n");
        record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/a.rs"]),
        )
        .expect("records");
        undo(&fixture.storage, &fixture.root, &recovery_args(no_scope())).expect("undoes");
        redo(&fixture.storage, &fixture.root, &recovery_args(no_scope())).expect("redoes");

        let output = history(
            &fixture.storage,
            &fixture.root,
            &HistoryArgs {
                agent: None,
                limit: 20,
            },
        )
        .expect("lists history");
        let lines: Vec<&str> = output.lines().collect();
        assert!(lines[0].contains("ID"), "{output}");
        assert!(lines[1].contains("redo"), "{output}");
        assert!(lines[2].contains("undo"), "{output}");

        let limited = history(
            &fixture.storage,
            &fixture.root,
            &HistoryArgs {
                agent: None,
                limit: 1,
            },
        )
        .expect("limits");
        assert_eq!(limited.lines().count(), 2, "{limited}");
    }

    #[test]
    fn status_counts_operations_and_reports_the_lock() {
        let fixture = Fixture::new();
        let output = status(
            &fixture.storage,
            &fixture.root,
            &StatusArgs { recover: false },
        )
        .expect("status");
        assert!(output.contains("0 total"), "{output}");
        assert!(output.contains("project lock: not held"), "{output}");

        fixture.write("src/a.rs", "alpha\n");
        record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/a.rs"]),
        )
        .expect("records");
        undo(&fixture.storage, &fixture.root, &recovery_args(no_scope())).expect("undoes");

        let output = status(
            &fixture.storage,
            &fixture.root,
            &StatusArgs { recover: false },
        )
        .expect("status");
        assert!(output.contains("1 total"), "{output}");
        assert!(output.contains("applied      1"), "{output}");
        assert!(output.contains("latest: #1 undo applied"), "{output}");

        let held = agentundo_storage::ProjectLock::acquire(&fixture.root).expect("locks");
        let output = status(
            &fixture.storage,
            &fixture.root,
            &StatusArgs { recover: false },
        )
        .expect("status");
        assert!(
            output.contains("project lock: held by this process (alive)"),
            "{output}"
        );
        drop(held);

        let output = status(
            &fixture.storage,
            &fixture.root,
            &StatusArgs { recover: false },
        )
        .expect("status");
        assert!(output.contains("project lock: not held"), "{output}");
    }

    #[test]
    fn status_reports_a_foreign_lock_owner() {
        let fixture = Fixture::new();
        let lock_path = fixture
            .root
            .join(agentundo_storage::project_lock::LOCK_DIR_NAME)
            .join(agentundo_storage::project_lock::LOCK_FILE_NAME);
        fs::create_dir_all(lock_path.parent().expect("lock dir")).expect("creates lock dir");
        let created_at_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock is after the epoch")
            .as_millis()
            .saturating_sub(42_000);
        let created_at_ms = u64::try_from(created_at_ms).expect("milliseconds fit");
        fs::write(
            &lock_path,
            format!("pid=999999\ncreated_at_ms={created_at_ms}\ntoken=foreign\n"),
        )
        .expect("writes lock");

        let output = status(
            &fixture.storage,
            &fixture.root,
            &StatusArgs { recover: false },
        )
        .expect("status");
        assert!(
            output.contains("project lock: held by pid 999999 for "),
            "{output}"
        );
        // pid 999999 is provably gone on a Unix host, so the lock is reported as
        // stale rather than looking identical to a live one. Windows has no
        // dependency-free way to prove a foreign pid is gone, so it reports the
        // age without claiming staleness and takes the lock over after the
        // stale timeout.
        #[cfg(unix)]
        assert!(
            output.contains("(stale, will be taken over on the next apply)"),
            "{output}"
        );
        #[cfg(not(unix))]
        assert!(output.contains("(state unknown)"), "{output}");
    }

    #[test]
    fn status_reports_an_unreadable_lock_without_failing() {
        let fixture = Fixture::new();
        let lock_path = fixture
            .root
            .join(agentundo_storage::project_lock::LOCK_DIR_NAME)
            .join(agentundo_storage::project_lock::LOCK_FILE_NAME);
        fs::create_dir_all(lock_path.parent().expect("lock dir")).expect("creates lock dir");
        fs::write(&lock_path, "not a lock file").expect("writes lock");

        let output = status(
            &fixture.storage,
            &fixture.root,
            &StatusArgs { recover: false },
        )
        .expect("status still succeeds");
        assert!(output.contains("project lock: state unknown"), "{output}");
    }

    #[test]
    fn status_recover_reconciles_interrupted_operations() {
        let fixture = Fixture::new();
        let project = fixture.project();
        fixture.write("src/a.rs", "alpha\n");

        let snapshot = fixture
            .storage
            .snapshots()
            .expect("snapshots")
            .store_bytes(b"alpha\n")
            .expect("stores");

        let journal = fixture.storage.recovery_journal();
        let operation_id = journal
            .create_operation_with_actions(
                NewRecoveryOperation {
                    project_id: project.id,
                    kind: RecoveryOperationKind::Undo,
                    scope_json: "{\"kind\":\"change_set\",\"id\":1}".to_string(),
                    fingerprint: "test".to_string(),
                    target_change_set_id: None,
                    redo_of: None,
                },
                &[NewFileAction {
                    path: "src/a.rs".to_string(),
                    action: RecoveryFileActionKind::Restore,
                    expected_current_hash: None,
                    target_hash: Some(snapshot.hash),
                }],
            )
            .expect("creates operation");
        journal
            .mark_status(
                operation_id,
                agentundo_storage::RecoveryOperationStatus::Applying,
                None,
            )
            .expect("marks applying");

        let output = status(
            &fixture.storage,
            &fixture.root,
            &StatusArgs { recover: true },
        )
        .expect("recovers");
        assert!(
            output.contains("reconciled 1 interrupted operation"),
            "{output}"
        );
        assert!(output.contains("applied"), "{output}");
    }

    #[test]
    fn commands_require_a_registered_project() {
        let fixture = Fixture::new();
        let other = fixture._temp.path().join("unregistered");
        fs::create_dir_all(&other).expect("creates directory");

        let error = record(&fixture.storage, &other, &record_args("codex", &["a.rs"]))
            .expect_err("unregistered project");
        assert!(error.to_string().contains("agentundo init"), "{error}");

        let error = status(&fixture.storage, &other, &StatusArgs { recover: false })
            .expect_err("unregistered project");
        assert!(error.to_string().contains("agentundo init"), "{error}");
    }

    #[test]
    fn record_reuses_a_given_session() {
        let fixture = Fixture::new();
        fixture.write("src/a.rs", "alpha\n");
        let session = fixture
            .storage
            .changes()
            .record_session(fixture.project().id, Some("codex"), None, Timestamp::now())
            .expect("records session");

        let mut args = record_args("codex", &["src/a.rs"]);
        args.session = Some(u64::try_from(session.get()).expect("positive"));
        let output = record(&fixture.storage, &fixture.root, &args).expect("records");
        assert!(
            output.contains(&format!("session: {}", session.get())),
            "{output}"
        );
    }

    #[test]
    fn record_stores_tracking_and_model_flags() {
        let fixture = Fixture::new();
        let project = fixture.project();
        fixture.write("src/a.rs", "alpha\n");

        let mut root_args = record_args("codex", &["src/a.rs"]);
        root_args.provider = Some("openai".to_string());
        root_args.model = Some("gpt-5".to_string());
        root_args.task = Some("AG-1".to_string());
        let output = record(&fixture.storage, &fixture.root, &root_args).expect("records root");
        assert!(output.contains("task: AG-1"), "{output}");
        assert!(output.contains("provider: openai"), "{output}");
        assert!(output.contains("model: gpt-5"), "{output}");

        let root = fixture
            .storage
            .changes()
            .change_sets_for_project(project.id, 1)
            .expect("lists")
            .into_iter()
            .next()
            .expect("recorded change set");
        assert_eq!(
            fixture
                .storage
                .changes()
                .session_tracking(root.session())
                .expect("reads tracking"),
            Some(agentundo_storage::SessionTrackingRecord {
                parent_session_id: None,
                task_ref: Some("AG-1".to_string()),
            })
        );
        assert_eq!(
            fixture
                .storage
                .changes()
                .operation_model(root.operation())
                .expect("reads model"),
            Some(agentundo_storage::OperationModelRecord {
                provider: Some("openai".to_string()),
                model: Some("gpt-5".to_string()),
            })
        );

        // A sub-agent session links to the orchestrator session, which must
        // exist and belong to the same project.
        fixture.write("src/b.rs", "beta\n");
        let mut child_args = record_args("codex", &["src/b.rs"]);
        child_args.task = Some("AG-1".to_string());
        child_args.parent_session = Some(u64::try_from(root.session().get()).expect("positive"));
        let output = record(&fixture.storage, &fixture.root, &child_args).expect("records child");
        assert!(
            output.contains(&format!("parent session: {}", root.session().get())),
            "{output}"
        );
        assert!(
            !output.contains("provider:"),
            "an omitted model is not printed: {output}"
        );

        let child = fixture
            .storage
            .changes()
            .change_sets_for_project(project.id, 1)
            .expect("lists")
            .into_iter()
            .next()
            .expect("recorded change set");
        assert_ne!(child.session(), root.session());
        assert_eq!(
            fixture
                .storage
                .changes()
                .session_tracking(child.session())
                .expect("reads tracking"),
            Some(agentundo_storage::SessionTrackingRecord {
                parent_session_id: Some(root.session()),
                task_ref: Some("AG-1".to_string()),
            })
        );

        // An unknown parent is reported instead of being stored.
        fixture.write("src/c.rs", "gamma\n");
        let mut unknown_parent = record_args("codex", &["src/c.rs"]);
        unknown_parent.parent_session = Some(9_999);
        let error = record(&fixture.storage, &fixture.root, &unknown_parent)
            .expect_err("unknown parent must fail");
        assert!(
            error.to_string().contains("parent session not found"),
            "{error}"
        );

        // The tracking flags describe a new session; they cannot silently do
        // nothing when an existing session is reused.
        let mut reused = record_args("codex", &["src/c.rs"]);
        reused.session = Some(u64::try_from(root.session().get()).expect("positive"));
        reused.task = Some("AG-2".to_string());
        let error = record(&fixture.storage, &fixture.root, &reused)
            .expect_err("task with --session must fail");
        assert!(error.to_string().contains("cannot be combined"), "{error}");

        let mut reused_parent = record_args("codex", &["src/c.rs"]);
        reused_parent.session = Some(u64::try_from(root.session().get()).expect("positive"));
        reused_parent.parent_session = Some(u64::try_from(root.session().get()).expect("positive"));
        let error = record(&fixture.storage, &fixture.root, &reused_parent)
            .expect_err("parent with --session must fail");
        assert!(error.to_string().contains("cannot be combined"), "{error}");
    }

    #[test]
    fn excerpts_are_truncated_to_one_line() {
        assert_eq!(excerpt("first line\nsecond line", 60), "first line");
        assert!(excerpt("abcdefghij", 5).ends_with('…'));
        assert_eq!(excerpt("", 5), "");
    }

    #[cfg(unix)]
    #[test]
    fn record_persists_the_real_permission_modes() {
        let fixture = Fixture::new();
        fixture.write("src/secret.rs", "secret\n");
        fixture.write("bin/tool", "#!/bin/sh\n");
        fixture.chmod("src/secret.rs", 0o600);
        fixture.chmod("bin/tool", 0o755);

        record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/secret.rs", "bin/tool"]),
        )
        .expect("records both files");

        let secret = fixture.recorded_change("src/secret.rs");
        assert_eq!(secret.after().expect("after").recorded_mode(), Some(0o600));
        assert_eq!(
            secret.after().expect("after").recorded_mode(),
            Some(fixture.mode("src/secret.rs"))
        );
        assert!(!secret.after().expect("after").executable);

        let tool = fixture.recorded_change("bin/tool");
        assert_eq!(tool.after().expect("after").recorded_mode(), Some(0o755));
        assert!(tool.after().expect("after").executable);
    }

    #[cfg(unix)]
    #[test]
    fn a_pure_chmod_does_not_record_a_change_set() {
        let fixture = Fixture::new();
        fixture.write("src/a.rs", "alpha\n");
        fixture.chmod("src/a.rs", 0o644);
        record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/a.rs"]),
        )
        .expect("records the creation");

        // The content and the executable bit are unchanged; only the permission
        // bits differ. Recording must keep reporting "unchanged" instead of
        // turning every chmod into a revision.
        fixture.chmod("src/a.rs", 0o600);
        let error = record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/a.rs"]),
        )
        .expect_err("a pure chmod is not a content change");
        assert!(error.to_string().contains("nothing to record"), "{error}");
        assert_eq!(fixture.change_sets(), 1);
    }

    #[test]
    fn legacy_rows_without_modes_still_read_as_none() {
        let fixture = Fixture::new();
        fixture.write("src/a.rs", "alpha\n");
        record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/a.rs"]),
        )
        .expect("records the creation");

        // Simulate a row written before migration 003: real hashes, NULL modes.
        let snapshots = fixture.storage.snapshots().expect("snapshots");
        let before = snapshots.store_bytes(b"legacy before").expect("stores");
        let after = snapshots.store_bytes(b"legacy after").expect("stores");
        fixture
            .storage
            .database()
            .with_connection(|connection| {
                connection.execute(
                    "INSERT INTO file_changes
                        (change_set_id, path, change_kind, before_hash, after_hash,
                         before_size, after_size, before_executable, after_executable)
                     VALUES (1, 'src/legacy.rs', 'modified', ?1, ?2, 13, 12, 0, 0)",
                    [before.hash.as_str(), after.hash.as_str()],
                )?;
                Ok(())
            })
            .expect("legacy row");

        let legacy = fixture.recorded_change("src/legacy.rs");
        assert_eq!(legacy.before().expect("before").recorded_mode(), None);
        assert_eq!(legacy.after().expect("after").recorded_mode(), None);
        assert!(!legacy.after().expect("after").executable);
    }

    #[cfg(unix)]
    #[test]
    fn record_rejects_a_symlinked_ancestor_directory() {
        use std::os::unix::fs::symlink;

        let fixture = Fixture::new();
        let outside = fixture._temp.path().join("outside");
        fs::create_dir_all(&outside).expect("creates outside directory");
        fs::write(outside.join("secret.rs"), "outside content\n").expect("writes outside file");
        symlink(&outside, fixture.root.join("src/linked")).expect("creates symlink");

        let error = record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/linked/secret.rs"]),
        )
        .expect_err("symlinked ancestor must be rejected");
        let message = error.to_string();
        assert!(
            message.contains("contains a symbolic link and is not recorded"),
            "{message}"
        );
        assert_eq!(fixture.change_sets(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn record_rejects_a_symlinked_leaf() {
        use std::os::unix::fs::symlink;

        let fixture = Fixture::new();
        let outside = fixture._temp.path().join("leaf.txt");
        fs::write(&outside, "outside content\n").expect("writes outside file");
        symlink(&outside, fixture.root.join("src/leaf.rs")).expect("creates symlink");

        let error = record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/leaf.rs"]),
        )
        .expect_err("symlinked leaf must be rejected");
        assert!(
            error
                .to_string()
                .contains("contains a symbolic link and is not recorded"),
            "{error}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn all_changed_rejects_a_recorded_path_that_became_a_symlinked_directory() {
        use std::os::unix::fs::symlink;

        let fixture = Fixture::new();
        fixture.write("src/a.rs", "alpha\n");
        record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/a.rs"]),
        )
        .expect("records the original file");

        // Replace the tracked directory with a link to content outside the
        // project: recording it would snapshot foreign bytes.
        let outside = fixture._temp.path().join("outside");
        fs::create_dir_all(&outside).expect("creates outside directory");
        fs::write(outside.join("a.rs"), "foreign\n").expect("writes outside file");
        fs::remove_dir_all(fixture.root.join("src")).expect("removes the recorded directory");
        symlink(&outside, fixture.root.join("src")).expect("creates symlink");

        let error = record(&fixture.storage, &fixture.root, &all_changed_args("codex"))
            .expect_err("a symlinked ancestor is not recorded");
        assert!(
            error
                .to_string()
                .contains("contains a symbolic link and is not recorded"),
            "{error}"
        );
        assert_eq!(fixture.change_sets(), 1, "nothing new may be recorded");
    }

    /// Builds a one-file plan for rendering tests.
    fn plan_with_action(action: FileActionType, target_mode: Option<u32>) -> UndoPlan {
        plan_with_action_state(action, target_mode, false)
    }

    /// Builds a one-file plan carrying an explicit idempotence flag, which is
    /// the signal the engine uses to skip a row entirely.
    fn plan_with_action_state(
        action: FileActionType,
        target_mode: Option<u32>,
        is_idempotent: bool,
    ) -> UndoPlan {
        let mut plan = UndoPlan::new(
            Selection::File {
                path: "src/a.rs".to_string(),
            },
            1,
            false,
        );
        plan.summary = "Undo plan".to_string();
        plan.file_actions.insert(
            "src/a.rs".to_string(),
            FileAction {
                path: "src/a.rs".to_string(),
                action,
                diff_preview: String::new(),
                has_conflict: false,
                conflict_reason: None,
                current_hash: None,
                target_hash: Some("hash".to_string()),
                expected_hash: None,
                target_executable: false,
                target_mode,
                is_idempotent,
                merge: None,
            },
        );
        plan
    }

    #[test]
    fn plan_renders_the_effective_target_mode() {
        // A recorded `0o600` and `0o755` are shown as they will be applied.
        let plan = plan_with_action(FileActionType::Restore, Some(0o600));
        assert!(
            render_plan(&plan).contains("\n    restore src/a.rs [mode 0600]"),
            "{}",
            render_plan(&plan)
        );
        let plan = plan_with_action(FileActionType::Restore, Some(0o755));
        assert!(
            render_plan(&plan).contains("\n    restore src/a.rs [mode 0755]"),
            "{}",
            render_plan(&plan)
        );

        // The setuid bit is dropped by the apply step, so it is not displayed.
        let plan = plan_with_action(FileActionType::Restore, Some(0o4755));
        let output = render_plan(&plan);
        assert!(output.contains("[mode 0755]"), "{output}");
        assert!(!output.contains("4755"), "{output}");
    }

    #[test]
    fn plan_marks_a_legacy_mode_instead_of_a_number() {
        let plan = plan_with_action(FileActionType::Restore, None);
        let output = render_plan(&plan);
        assert!(
            output.contains("restore src/a.rs [mode legacy: not recorded]"),
            "{output}"
        );
        // No fabricated bits: the apply step keeps the current bits or uses a
        // private default, so no four-digit mode may appear.
        assert!(!output.contains("[mode 0"), "{output}");
    }

    #[test]
    fn plan_renders_the_mode_for_restore_anyway_before_the_conflict_marker() {
        let mut plan = plan_with_action(FileActionType::RestoreAnyway, Some(0o644));
        if let Some(action) = plan.file_actions.get_mut("src/a.rs") {
            action.has_conflict = true;
            action.conflict_reason = Some("modified outside AgentUndo".to_string());
        }
        let output = render_plan(&plan);
        assert!(
            output.contains("restore_anyway src/a.rs [mode 0644] [conflict]"),
            "{output}"
        );
    }

    #[test]
    fn plan_renders_no_mode_for_delete_or_keep_current() {
        // The file disappears, so its bits are not part of the approval surface.
        let plan = plan_with_action(FileActionType::Delete, Some(0o600));
        let output = render_plan(&plan);
        assert!(output.contains("\n    delete src/a.rs"), "{output}");
        assert!(!output.contains("[mode"), "{output}");

        // A kept row is not written either, even though the plan carries bits.
        let plan = plan_with_action(FileActionType::KeepCurrent, Some(0o600));
        let output = render_plan(&plan);
        assert!(output.contains("\n    keep_current src/a.rs"), "{output}");
        assert!(!output.contains("[mode"), "{output}");
    }

    #[test]
    fn plan_renders_no_mode_for_an_idempotent_restore() {
        // The engine skips an idempotent row before writing the file or applying
        // any bits, so advertising a mode on it would be an untruth. The row
        // still says it is already at target.
        let plan = plan_with_action_state(FileActionType::Restore, Some(0o644), true);
        let output = render_plan(&plan);
        assert!(
            output.contains("\n    restore src/a.rs [already at target]"),
            "{output}"
        );
        assert!(
            !output.contains("[mode"),
            "an idempotent restore must not render a mode marker: {output}"
        );
        assert!(!output.contains("0644"), "{output}");

        // Same for a legacy record: no bits are recorded and none are applied.
        let plan = plan_with_action_state(FileActionType::Restore, None, true);
        let output = render_plan(&plan);
        assert!(output.contains("[already at target]"), "{output}");
        assert!(
            !output.contains("legacy: not recorded"),
            "an idempotent restore must not render the legacy marker: {output}"
        );
    }

    #[test]
    fn plan_does_not_mark_keep_current_as_already_at_target() {
        // Guards the gating pair: only the idempotence flag suppresses the mode
        // marker, and only restore-type actions would have carried one anyway.
        let plan = plan_with_action(FileActionType::KeepCurrent, None);
        let output = render_plan(&plan);
        assert!(!output.contains("[mode"), "{output}");
        assert!(!output.contains("[already at target]"), "{output}");
    }

    #[cfg(unix)]
    #[test]
    fn undo_plan_shows_the_recorded_mode_of_the_restored_file() {
        let fixture = Fixture::new();
        fixture.write("src/a.rs", "v1\n");
        fixture.chmod("src/a.rs", 0o600);
        record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/a.rs"]),
        )
        .expect("records the creation");

        fixture.write("src/a.rs", "v2\n");
        fixture.chmod("src/a.rs", 0o600);
        record(
            &fixture.storage,
            &fixture.root,
            &record_args("codex", &["src/a.rs"]),
        )
        .expect("records the modification");

        let mut dry = recovery_args(no_scope());
        dry.dry_run = true;
        let output = undo(&fixture.storage, &fixture.root, &dry).expect("plans the undo");
        assert!(output.contains("restore src/a.rs [mode 0600]"), "{output}");
    }
}
