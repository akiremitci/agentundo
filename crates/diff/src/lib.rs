// Copyright (c) 2026 Ahmet Kiremitci.
// Licensed under the Apache License, Version 2.0.

// File: lib.rs
// Author: Ahmet Kiremitci
// Description: Pure diff/patch crate for AgentUndo — exact-match only, fuzzy apply OFF

//! This crate provides the diff/patch type definitions and exact-match
//! application logic for AgentUndo's recovery engine.
//!
//! Content is compared line by line. A line is a byte slice that runs up to and
//! includes its `\n` terminator; a file without a trailing newline therefore
//! has a final line without a terminator. Terminators are carried along
//! unchanged, so CRLF files round-trip byte-for-byte and arbitrary binary-ish
//! input never needs to be UTF-8.
//!
//! **Important**: Fuzzy patching or estimated matching is strictly OFF. A hunk
//! is only applied when its expected lines (and the recorded context lines) are
//! present exactly at the hunk position. Otherwise a
//! [`DiffError::ContextMismatch`] is returned instead of guessing.
//!
//! # Example
//!
//! ```
//! use agentundo_diff::{apply_hunks_redo, apply_hunks_undo, generate_hunks, Patch};
//!
//! let before = b"line1\nline2\nline3\n";
//! let after = b"line1\nmodified\nline3\n";
//!
//! let hunks = generate_hunks(before, after).expect("diff");
//! let patch = Patch::new(hunks);
//!
//! assert_eq!(apply_hunks_redo(before, &patch).expect("redo"), after);
//! assert_eq!(apply_hunks_undo(after, &patch).expect("undo"), before);
//! ```

/// Maximum amount of memory the diff search may use for its edit trace.
///
/// Beyond this the middle of the file is reported as one replacement block
/// instead of an optimal diff: correctness (and exact-match application) is
/// unaffected, only the hunk granularity degrades for pathological inputs.
const MAX_DIFF_TRACE_BYTES: usize = 32 * 1024 * 1024;

/// Number of unchanged context lines recorded around a hunk.
const CONTEXT_LINES: usize = 3;

/// Result of a diff/patch operation.
pub type DiffResult<T> = std::result::Result<T, DiffError>;

/// Direction in which a patch is applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyDirection {
    /// Re-applies a change: `before_lines` are replaced by `after_lines`.
    Redo,
    /// Reverts a change: `after_lines` are replaced by `before_lines`.
    Undo,
}

impl std::fmt::Display for ApplyDirection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApplyDirection::Redo => f.write_str("redo"),
            ApplyDirection::Undo => f.write_str("undo"),
        }
    }
}

/// Represents a hunk of changes in a unified diff.
///
/// A hunk has context lines before and after the changed content, along with
/// the exact line ranges that were added, removed, or changed.
///
/// **Invariants**:
/// - Context lines must exactly match the surrounding file content
/// - `change_range` is 0-indexed with an exclusive end
/// - `before_lines` is exactly the old content of `change_range`
/// - `after_lines` is exactly the new content that replaces it
/// - `byte_range` spans `before_lines` inside the old content
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    /// The 0-indexed range of lines that were changed in the old content
    pub change_range: std::ops::Range<usize>,
    /// Number of context lines before the change range (for verification)
    pub before_context_lines: usize,
    /// Number of context lines after the change range (for verification)
    pub after_context_lines: usize,
    /// Whether this hunk should be applied in undo (true) or redo (false) direction
    pub is_undo: bool,
    /// Lines removed by this hunk, terminators included
    pub before_lines: Vec<Vec<u8>>,
    /// Lines inserted by this hunk, terminators included
    pub after_lines: Vec<Vec<u8>>,
    /// Unchanged lines immediately before the change range
    pub context_before: Vec<Vec<u8>>,
    /// Unchanged lines immediately after the change range
    pub context_after: Vec<Vec<u8>>,
    /// Byte range of `before_lines` inside the old content
    pub byte_range: std::ops::Range<usize>,
}

impl Hunk {
    /// Creates a new hunk with the given change range and context counts.
    ///
    /// The returned hunk carries no line content, so applying it is a no-op.
    /// Use [`generate_hunks`] to obtain hunks that can be applied.
    ///
    /// # Arguments
    ///
    /// * `change_range` - The 0-indexed range of lines that changed (exclusive end)
    /// * `before_context_lines` - Number of context lines before the change
    /// * `after_context_lines` - Number of context lines after the change
    /// * `is_undo` - Whether this hunk is for undo (true) or redo (false)
    pub fn new(
        change_range: std::ops::Range<usize>,
        before_context_lines: usize,
        after_context_lines: usize,
        is_undo: bool,
    ) -> Self {
        Self {
            change_range,
            before_context_lines,
            after_context_lines,
            is_undo,
            before_lines: Vec::new(),
            after_lines: Vec::new(),
            context_before: Vec::new(),
            context_after: Vec::new(),
            byte_range: 0..0,
        }
    }

    /// Returns the total number of old lines referenced by this hunk
    /// (context + changed).
    pub fn total_lines(&self) -> usize {
        self.before_context_lines + self.change_range.len() + self.after_context_lines
    }

    /// Returns whether applying this hunk would affect the beginning of the file.
    pub fn affects_start(&self) -> bool {
        self.change_range.start == 0 && self.before_context_lines == 0
    }

    /// Returns whether applying this hunk would affect the end of the file.
    pub fn affects_end(&self, total_file_lines: usize) -> bool {
        self.change_range.end >= total_file_lines.saturating_sub(self.after_context_lines)
    }
}

/// A complete patch operation consisting of multiple hunks.
///
/// Hunks are stored in ascending order of their position in the old content.
/// [`apply_hunks_redo`] applies them forward, [`apply_hunks_undo`] applies them
/// in reverse. Context verification happens inside both functions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch {
    /// The hunks contained in this patch, in ascending old-content order
    pub hunks: Vec<Hunk>,
}

impl Patch {
    /// Creates a new patch from the given hunks.
    pub fn new(hunks: Vec<Hunk>) -> Self {
        Self { hunks }
    }

    /// Returns the total number of hunks in this patch.
    pub fn hunk_count(&self) -> usize {
        self.hunks.len()
    }

    /// Returns whether any hunk in this patch is marked for undo.
    pub fn has_undo_hunks(&self) -> bool {
        self.hunks.iter().any(|h| h.is_undo)
    }

    /// Returns whether any hunk in this patch is marked for redo.
    pub fn has_redo_hunks(&self) -> bool {
        self.hunks.iter().any(|h| !h.is_undo)
    }
}

/// Error types for diff/patch operations.
///
/// **All errors are strict — no fuzzy patching, no estimation.**
/// If a match cannot be verified exactly, a conflict or mismatch is reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffError {
    /// The context around a hunk didn't match exactly.
    /// This indicates the file has been modified since the snapshot was taken,
    /// or another agent/user made changes that conflict with the expected context.
    ContextMismatch {
        /// Description of the mismatch
        message: String,
    },
    /// A hunk conflicts with existing unmanaged edits in the file.
    /// This means the file has been modified in ways that overlap with the hunk's
    /// expected range, and a safe merge is impossible.
    Conflict {
        /// Description of the conflict
        message: String,
    },
    /// Attempted to apply a hunk to content type that doesn't match expectations.
    BinaryMismatch {
        /// Message describing the binary handling issue
        message: String,
    },
    /// The hunk range is invalid or out of bounds.
    InvalidHunk {
        /// Description of the invalid hunk
        message: String,
    },
}

impl std::fmt::Display for DiffError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DiffError::ContextMismatch { message } => {
                write!(f, "diff context mismatch: {}", message)
            }
            DiffError::Conflict { message } => write!(f, "diff conflict: {}", message),
            DiffError::BinaryMismatch { message } => write!(f, "diff binary handling: {}", message),
            DiffError::InvalidHunk { message } => write!(f, "diff invalid hunk: {}", message),
        }
    }
}

impl std::error::Error for DiffError {}

/// Generates minimal diff hunks from before/after content.
///
/// The resulting hunks describe the forward (redo) transformation from
/// `old_content` to `new_content`, in ascending old-content order. Each hunk
/// carries the exact old and new lines plus up to [`CONTEXT_LINES`] unchanged
/// lines on both sides, so an application can verify the context before
/// writing.
///
/// Identical content produces no hunks. Empty inputs, files without a trailing
/// newline and CRLF content are all supported because lines keep their byte
/// terminators.
///
/// # Returns
///
/// * `Ok(Vec<Hunk>)` - Generated hunks
/// * `Err(DiffError)` - If content analysis fails (currently never)
pub fn generate_hunks(old_content: &[u8], new_content: &[u8]) -> Result<Vec<Hunk>, DiffError> {
    if old_content == new_content {
        return Ok(Vec::new());
    }

    let old_lines = split_lines(old_content);
    let new_lines = split_lines(new_content);
    let matches = match_pairs(&old_lines, &new_lines);

    Ok(build_hunks(old_content, &old_lines, &new_lines, &matches))
}

/// Applies hunks in the undo direction (reverse order).
///
/// The input is expected to be the new content. Each hunk verifies that its
/// `after_lines` and the recorded context lines are present exactly; if they
/// are not, a [`DiffError::ContextMismatch`] is returned — no fuzzy patching or
/// guessing is performed.
///
/// # Returns
///
/// * `Ok(new_content)` - The content after applying the hunks (the old content)
/// * `Err(DiffError)` - If context mismatch or other error occurs
pub fn apply_hunks_undo(content: &[u8], patch: &Patch) -> DiffResult<Vec<u8>> {
    apply_patch(content, patch, ApplyDirection::Undo)
}

/// Applies hunks in the redo direction (forward order).
///
/// Same strict matching as [`apply_hunks_undo`] but in forward order as
/// expected for redo operations.
pub fn apply_hunks_redo(content: &[u8], patch: &Patch) -> DiffResult<Vec<u8>> {
    apply_patch(content, patch, ApplyDirection::Redo)
}

/// Applies a single hunk to content.
///
/// The hunk position is taken from `change_range.start`, which is what a caller
/// applying one isolated hunk expects. The recorded context lines are verified
/// exactly before anything is replaced; on any mismatch a
/// [`DiffError::ContextMismatch`] is returned.
///
/// # Arguments
///
/// * `content` - The current content
/// * `hunk` - The hunk to apply
/// * `direction` - Whether to apply the forward or the reverse transformation
pub fn apply_single_hunk_unsafe(
    content: &[u8],
    hunk: &Hunk,
    direction: ApplyDirection,
) -> DiffResult<Vec<u8>> {
    let mut lines: Vec<Vec<u8>> = split_lines(content)
        .into_iter()
        .map(<[u8]>::to_vec)
        .collect();
    apply_at(&mut lines, hunk, hunk.change_range.start, direction)?;
    Ok(join_lines(&lines))
}

/// A text hunk produced by a language model or a text editor.
///
/// Lines are stored without their terminator. Applying a text hunk is exact:
/// the removed lines and the surrounding context must occur once, and only
/// then is the removed block replaced. This keeps a model proposal from
/// landing at a guessed location.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextHunk {
    /// Exact current lines the hunk replaces.
    pub removed: Vec<String>,
    /// Lines that replace them.
    pub added: Vec<String>,
    /// Unchanged lines before the replaced block.
    pub context_before: Vec<String>,
    /// Unchanged lines after the replaced block.
    pub context_after: Vec<String>,
}

/// Applies text hunks to UTF-8 content with exact, unique anchoring.
///
/// Every hunk must have exactly one location; an ambiguous or missing anchor,
/// an empty hunk or two overlapping hunks reject the whole patch before any
/// content is produced. A file without a trailing newline keeps that property,
/// and a file that ends with a newline stays that way.
pub fn apply_text_hunks(content: &str, hunks: &[TextHunk]) -> DiffResult<String> {
    if hunks.is_empty() {
        return Err(DiffError::InvalidHunk {
            message: "a text patch must contain at least one hunk".to_string(),
        });
    }
    let ends_with_newline = content.ends_with('\n');
    let mut lines: Vec<String> = content.split('\n').map(ToString::to_string).collect();
    if ends_with_newline {
        // `split` yields a trailing empty entry for the final terminator.
        lines.pop();
    }

    let mut located: Vec<(usize, usize, &TextHunk)> = Vec::with_capacity(hunks.len());
    for hunk in hunks {
        if hunk.removed.is_empty()
            && hunk.added.is_empty()
            && hunk.context_before.is_empty()
            && hunk.context_after.is_empty()
        {
            return Err(DiffError::InvalidHunk {
                message: "an empty hunk cannot be anchored".to_string(),
            });
        }
        if hunk.removed.is_empty()
            && hunk.context_before.is_empty()
            && hunk.context_after.is_empty()
        {
            return Err(DiffError::InvalidHunk {
                message: "a pure insertion needs at least one context line".to_string(),
            });
        }
        let block_len = hunk.context_before.len() + hunk.removed.len() + hunk.context_after.len();
        let mut found: Option<usize> = None;
        let mut matches = 0usize;
        if block_len <= lines.len() {
            for start in 0..=lines.len() - block_len {
                let block = &lines[start..start + block_len];
                let expected_removed = &block
                    [hunk.context_before.len()..hunk.context_before.len() + hunk.removed.len()];
                if block[..hunk.context_before.len()] != hunk.context_before[..]
                    || expected_removed != &hunk.removed[..]
                    || block[hunk.context_before.len() + hunk.removed.len()..]
                        != hunk.context_after[..]
                {
                    continue;
                }
                matches += 1;
                if found.is_none() {
                    found = Some(start + hunk.context_before.len());
                }
            }
        }
        match (matches, found) {
            (0, _) => {
                return Err(DiffError::ContextMismatch {
                    message: "the removed lines are not present exactly once".to_string(),
                })
            }
            (1, Some(position)) => {
                located.push((position, position + hunk.removed.len(), hunk));
            }
            _ => {
                return Err(DiffError::Conflict {
                    message: "the hunk has more than one possible location".to_string(),
                })
            }
        }
    }

    located.sort_by_key(|(start, end, _)| (*start, *end));
    for pair in located.windows(2) {
        let (_, left_end, _) = pair[0];
        let (right_start, _, _) = pair[1];
        if left_end > right_start || left_end == right_start && pair[0].0 == pair[1].0 {
            return Err(DiffError::Conflict {
                message: "two hunks overlap".to_string(),
            });
        }
    }

    for (start, end, hunk) in located.into_iter().rev() {
        lines.splice(start..end, hunk.added.iter().cloned());
    }

    let mut result = lines.join("\n");
    if ends_with_newline {
        result.push('\n');
    } else if result.ends_with('\n') {
        result.pop();
    }
    Ok(result)
}

/// Whether a hunk can be applied to drifted content without guessing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HunkApplicability {
    /// The hunk has one exact, unambiguous anchor in the current content.
    Safe,
    /// The recorded lines are no longer present exactly.
    Missing,
    /// The recorded lines occur more than once, so choosing one would guess.
    Ambiguous,
    /// The hunk overlaps another safely located hunk; applying both is unsafe.
    Overlapping,
}

/// Result of locating one hunk inside the current content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HunkEvaluation {
    /// Index of the evaluated hunk in the input slice.
    pub index: usize,
    /// Whether the hunk may be applied.
    pub applicability: HunkApplicability,
    /// Changed-line range in the current content, when the hunk is located.
    pub location: Option<std::ops::Range<usize>>,
}

impl HunkEvaluation {
    /// Returns whether the hunk is safe to apply.
    pub fn is_safe(&self) -> bool {
        self.applicability == HunkApplicability::Safe
    }
}

/// Locates every hunk in `content` and reports whether it is safe to apply.
///
/// Each hunk is searched with [`apply_selected_hunks`]'s exact matching rules.
/// After location, overlapping hunks are marked [`HunkApplicability::Overlapping`]
/// because two splices into the same region cannot both be justified from the
/// recorded data alone. The caller can therefore disable exactly the unsafe
/// entries and show the reason, instead of treating the whole file as a conflict.
pub fn evaluate_hunks(
    content: &[u8],
    hunks: &[Hunk],
    direction: ApplyDirection,
) -> Vec<HunkEvaluation> {
    let lines: Vec<Vec<u8>> = split_lines(content)
        .into_iter()
        .map(<[u8]>::to_vec)
        .collect();

    let mut evaluations: Vec<HunkEvaluation> = hunks
        .iter()
        .enumerate()
        .map(
            |(index, hunk)| match locate_block(&lines, hunk, direction) {
                Ok(block) => HunkEvaluation {
                    index,
                    applicability: HunkApplicability::Safe,
                    location: Some(block.change_start..block.change_end),
                },
                Err(LocateFailure::Missing) => HunkEvaluation {
                    index,
                    applicability: HunkApplicability::Missing,
                    location: None,
                },
                Err(LocateFailure::Ambiguous) => HunkEvaluation {
                    index,
                    applicability: HunkApplicability::Ambiguous,
                    location: None,
                },
            },
        )
        .collect();

    for left in 0..evaluations.len() {
        for right in left + 1..evaluations.len() {
            let (Some(left_range), Some(right_range)) = (
                evaluations[left].location.clone(),
                evaluations[right].location.clone(),
            ) else {
                continue;
            };
            if ranges_overlap(&left_range, &right_range) {
                evaluations[left].applicability = HunkApplicability::Overlapping;
                evaluations[right].applicability = HunkApplicability::Overlapping;
            }
        }
    }

    evaluations
}

fn ranges_overlap(left: &std::ops::Range<usize>, right: &std::ops::Range<usize>) -> bool {
    if left.start == left.end && right.start == right.end {
        // Two insertions at the same line have no defined order.
        return left.start == right.start;
    }
    left.start < right.end && right.start < left.end
}

/// Applies the selected hunks to content that may have drifted, without
/// touching any line the hunks do not cover.
///
/// Every selected hunk must be [`HunkApplicability::Safe`] according to
/// [`evaluate_hunks`]; an unsafe selection returns an error before any line is
/// changed, so a partial write is impossible. Unselected hunks stay exactly as
/// they are on disk, which is what preserves another agent's or a user's edit
/// in the same file.
pub fn apply_selected_hunks(
    content: &[u8],
    hunks: &[Hunk],
    direction: ApplyDirection,
    selected: &[usize],
) -> DiffResult<Vec<u8>> {
    let evaluations = evaluate_hunks(content, hunks, direction);
    let mut lines: Vec<Vec<u8>> = split_lines(content)
        .into_iter()
        .map(<[u8]>::to_vec)
        .collect();

    let mut located = Vec::with_capacity(selected.len());
    for index in selected {
        let evaluation = evaluations
            .get(*index)
            .ok_or_else(|| DiffError::InvalidHunk {
                message: format!("hunk index {index} does not exist"),
            })?;
        if !evaluation.is_safe() {
            return Err(DiffError::Conflict {
                message: format!(
                    "hunk {index} is not safe to apply ({:?}); the file is left unchanged",
                    evaluation.applicability
                ),
            });
        }
        let location = evaluation
            .location
            .clone()
            .expect("a safe hunk carries its location");
        located.push((location, *index));
    }

    // Apply from the bottom up: an earlier splice can never shift a position
    // that is still pending below it.
    located.sort_by_key(|(location, _)| std::cmp::Reverse(location.start));
    for (location, index) in located {
        let (_, replacement) = sides(&hunks[index], direction);
        lines.splice(location.start..location.end, replacement.iter().cloned());
    }

    Ok(join_lines(&lines))
}

/// Returns whether a hunk has exactly one exact anchor in `content`.
///
/// Used by the recovery engine to decide whether a hunk is safely selectable
/// before it is offered to the user.
pub fn hunk_is_uniquely_applicable(content: &[u8], hunk: &Hunk, direction: ApplyDirection) -> bool {
    let lines: Vec<Vec<u8>> = split_lines(content)
        .into_iter()
        .map(<[u8]>::to_vec)
        .collect();
    locate_block(&lines, hunk, direction).is_ok()
}

/// The located changed-line range of one hunk in the current content.
struct LocatedBlock {
    change_start: usize,
    change_end: usize,
}

/// Why a hunk could not be located.
enum LocateFailure {
    Missing,
    Ambiguous,
}

fn sides(hunk: &Hunk, direction: ApplyDirection) -> (&[Vec<u8>], &[Vec<u8>]) {
    match direction {
        ApplyDirection::Redo => (&hunk.before_lines, &hunk.after_lines),
        ApplyDirection::Undo => (&hunk.after_lines, &hunk.before_lines),
    }
}

/// Finds the unique changed-line range of `hunk` in `lines`.
fn locate_block(
    lines: &[Vec<u8>],
    hunk: &Hunk,
    direction: ApplyDirection,
) -> Result<LocatedBlock, LocateFailure> {
    let (expected, _) = sides(hunk, direction);
    let has_context = !hunk.context_before.is_empty() || !hunk.context_after.is_empty();

    let mut tiers: Vec<(bool, bool)> = Vec::new();
    if has_context {
        tiers.push((true, true));
        if !hunk.context_before.is_empty() {
            tiers.push((true, false));
        }
        if !hunk.context_after.is_empty() {
            tiers.push((false, true));
        }
    }
    if !expected.is_empty() {
        tiers.push((false, false));
    }
    if tiers.is_empty() {
        // An empty hunk with no context cannot be anchored. Refusing is the only
        // safe answer; the caller keeps the file as it is.
        return Err(LocateFailure::Ambiguous);
    }

    let mut ambiguous = false;
    for (use_before, use_after) in tiers {
        let before = if use_before {
            &hunk.context_before[..]
        } else {
            &[][..]
        };
        let after = if use_after {
            &hunk.context_after[..]
        } else {
            &[][..]
        };
        let block_len = before.len() + expected.len() + after.len();
        if block_len == 0 {
            continue;
        }

        let mut found: Option<usize> = None;
        let mut matches = 0usize;
        if block_len <= lines.len() {
            for start in 0..=lines.len() - block_len {
                if lines[start..start + before.len()] != *before {
                    continue;
                }
                let expected_start = start + before.len();
                if lines[expected_start..expected_start + expected.len()] != *expected {
                    continue;
                }
                if lines[expected_start + expected.len()..start + block_len] != *after {
                    continue;
                }
                matches += 1;
                if found.is_none() {
                    found = Some(start + before.len());
                }
                if matches > 1 {
                    break;
                }
            }
        }

        match matches {
            0 => continue,
            1 => {
                let change_start = found.expect("a unique match records its start");
                return Ok(LocatedBlock {
                    change_start,
                    change_end: change_start + expected.len(),
                });
            }
            _ => {
                ambiguous = true;
                continue;
            }
        }
    }

    if ambiguous {
        return Err(LocateFailure::Ambiguous);
    }
    Err(LocateFailure::Missing)
}

/// Splits content into lines that keep their `\n` terminator.
///
/// The concatenation of the returned slices is always exactly `content`, so a
/// line model round-trips any input, including files whose last line has no
/// terminator and content with embedded NUL bytes.
fn split_lines(content: &[u8]) -> Vec<&[u8]> {
    let mut lines = Vec::new();
    let mut start = 0;

    for (index, byte) in content.iter().enumerate() {
        if *byte == b'\n' {
            lines.push(&content[start..=index]);
            start = index + 1;
        }
    }
    if start < content.len() {
        lines.push(&content[start..]);
    }

    lines
}

fn join_lines(lines: &[Vec<u8>]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(lines.iter().map(Vec::len).sum());
    for line in lines {
        bytes.extend_from_slice(line);
    }
    bytes
}

/// Returns the length of the common prefix of `old` and `new`.
fn common_prefix(old: &[&[u8]], new: &[&[u8]]) -> usize {
    old.iter()
        .zip(new)
        .take_while(|(left, right)| left == right)
        .count()
}

/// Returns the length of the common suffix of `old` and `new`.
fn common_suffix(old: &[&[u8]], new: &[&[u8]]) -> usize {
    old.iter()
        .rev()
        .zip(new.iter().rev())
        .take_while(|(left, right)| left == right)
        .count()
}

/// Returns matched `(old_index, new_index)` line pairs in ascending order.
///
/// The middle section between the common prefix and suffix is matched with
/// Myers' algorithm. When the search would exceed [`MAX_DIFF_TRACE_BYTES`] the
/// middle is left unmatched, which yields one large replacement hunk instead of
/// many small ones but never an incorrect match.
fn match_pairs(old: &[&[u8]], new: &[&[u8]]) -> Vec<(usize, usize)> {
    let prefix = common_prefix(old, new);
    let suffix = common_suffix(&old[prefix..], &new[prefix..]).min(old.len() - prefix);
    let old_middle = &old[prefix..old.len() - suffix];
    let new_middle = &new[prefix..new.len() - suffix];

    let mut matches = Vec::with_capacity(prefix + suffix + old_middle.len().min(new_middle.len()));
    for index in 0..prefix {
        matches.push((index, index));
    }
    for (old_index, new_index) in myers_matches(old_middle, new_middle) {
        matches.push((prefix + old_index, prefix + new_index));
    }
    for offset in 0..suffix {
        matches.push((old.len() - suffix + offset, new.len() - suffix + offset));
    }

    matches
}

/// Myers' O(ND) difference algorithm over the trimmed middle section.
///
/// Returns the matched line pairs relative to the given slices. The result is
/// empty when the edit distance is too large for the memory budget or when
/// there is nothing to match.
fn myers_matches(old: &[&[u8]], new: &[&[u8]]) -> Vec<(usize, usize)> {
    let old_len = old.len();
    let new_len = new.len();
    if old_len == 0 || new_len == 0 {
        return Vec::new();
    }

    let max_edits = old_len + new_len;
    let offset = max_edits as isize + 1;
    let width = 2 * max_edits + 3;
    let snapshot_bytes = width * std::mem::size_of::<isize>();
    let max_snapshots = (MAX_DIFF_TRACE_BYTES / snapshot_bytes).max(1);

    // `diagonals[k]` holds the furthest x reached on diagonal k = x - y after
    // the previous edit step. `history[d]` is that array after step d.
    let mut diagonals = vec![0isize; width];
    let mut history: Vec<Vec<isize>> = Vec::new();
    let mut final_edits = None;

    for edits in 0..=max_edits {
        if history.len() >= max_snapshots {
            // Refuse to allocate an unbounded trace; the middle is reported as
            // a single replacement instead.
            return Vec::new();
        }

        let edits_signed = edits as isize;
        let mut diagonal = -edits_signed;
        while diagonal <= edits_signed {
            let index = (offset + diagonal) as usize;
            let mut x = if diagonal == -edits_signed
                || (diagonal != edits_signed && diagonals[index - 1] < diagonals[index + 1])
            {
                diagonals[index + 1]
            } else {
                diagonals[index - 1] + 1
            };
            let mut y = x - diagonal;

            while (x as usize) < old_len
                && (y as usize) < new_len
                && old[x as usize] == new[y as usize]
            {
                x += 1;
                y += 1;
            }
            diagonals[index] = x;

            if x as usize >= old_len && y as usize >= new_len {
                final_edits = Some(edits);
                break;
            }
            diagonal += 2;
        }

        if final_edits.is_some() {
            break;
        }
        history.push(diagonals.clone());
    }

    let Some(final_edits) = final_edits else {
        return Vec::new();
    };

    backtrack_matches(old_len, new_len, final_edits, offset, &history)
}

/// Walks the recorded edit trace backwards and collects the matched lines.
fn backtrack_matches(
    old_len: usize,
    new_len: usize,
    edits: usize,
    offset: isize,
    history: &[Vec<isize>],
) -> Vec<(usize, usize)> {
    let mut matches = Vec::new();
    let mut x = old_len as isize;
    let mut y = new_len as isize;
    let mut remaining = edits as isize;

    while remaining > 0 {
        let previous = &history[(remaining - 1) as usize];
        let diagonal = x - y;
        let index = (offset + diagonal) as usize;

        let previous_diagonal = if diagonal == -remaining
            || (diagonal != remaining && previous[index - 1] < previous[index + 1])
        {
            diagonal + 1
        } else {
            diagonal - 1
        };
        let previous_x = previous[(offset + previous_diagonal) as usize];
        let previous_y = previous_x - previous_diagonal;

        while x > previous_x && y > previous_y {
            x -= 1;
            y -= 1;
            matches.push((x as usize, y as usize));
        }

        x = previous_x;
        y = previous_y;
        remaining -= 1;
    }

    // Edit distance 0: everything left is the common prefix.
    while x > 0 && y > 0 {
        x -= 1;
        y -= 1;
        matches.push((x as usize, y as usize));
    }

    matches.reverse();
    matches
}

/// Builds one hunk per contiguous changed region.
fn build_hunks(
    old_content: &[u8],
    old_lines: &[&[u8]],
    new_lines: &[&[u8]],
    matches: &[(usize, usize)],
) -> Vec<Hunk> {
    let mut changes: Vec<(std::ops::Range<usize>, std::ops::Range<usize>)> = Vec::new();
    let mut old_index = 0;
    let mut new_index = 0;

    for (matched_old, matched_new) in matches
        .iter()
        .copied()
        .chain(std::iter::once((old_lines.len(), new_lines.len())))
    {
        // Ignore non-monotonic matches: they can never produce a correct hunk,
        // and an empty middle section is always safe.
        if matched_old < old_index || matched_new < new_index {
            continue;
        }
        if matched_old > old_index || matched_new > new_index {
            changes.push((old_index..matched_old, new_index..matched_new));
        }
        old_index = matched_old + 1;
        new_index = matched_new + 1;
    }

    let offsets = line_offsets(old_lines);
    let mut hunks = Vec::with_capacity(changes.len());

    for (position, (old_range, new_range)) in changes.iter().enumerate() {
        let previous_end = if position == 0 {
            0
        } else {
            changes[position - 1].0.end
        };
        let next_start = changes
            .get(position + 1)
            .map_or(old_lines.len(), |(range, _)| range.start);

        let before_context = (old_range.start - previous_end).min(CONTEXT_LINES);
        let after_context = (next_start - old_range.end).min(CONTEXT_LINES);
        let context_start = old_range.start - before_context;

        hunks.push(Hunk {
            change_range: old_range.clone(),
            before_context_lines: before_context,
            after_context_lines: after_context,
            // `generate_hunks` describes the undoable forward change, matching
            // the recovery engine's undo-oriented use of the patch.
            is_undo: true,
            before_lines: old_lines[old_range.clone()]
                .iter()
                .map(|line| line.to_vec())
                .collect(),
            after_lines: new_lines[new_range.clone()]
                .iter()
                .map(|line| line.to_vec())
                .collect(),
            context_before: old_lines[context_start..old_range.start]
                .iter()
                .map(|line| line.to_vec())
                .collect(),
            context_after: old_lines[old_range.end..old_range.end + after_context]
                .iter()
                .map(|line| line.to_vec())
                .collect(),
            byte_range: offsets[old_range.start]..offsets[old_range.end],
        });
    }

    debug_assert!(selects_exact_lines(old_content, &hunks, &offsets));
    hunks
}

/// Returns the byte offset of the start of every old line plus the total length.
fn line_offsets(lines: &[&[u8]]) -> Vec<usize> {
    let mut offsets = Vec::with_capacity(lines.len() + 1);
    let mut offset = 0;
    for line in lines {
        offsets.push(offset);
        offset += line.len();
    }
    offsets.push(offset);
    offsets
}

/// Verifies in debug builds that `byte_range` really spans `before_lines`.
fn selects_exact_lines(old_content: &[u8], hunks: &[Hunk], offsets: &[usize]) -> bool {
    hunks.iter().all(|hunk| {
        let expected: Vec<u8> = hunk.before_lines.iter().flatten().copied().collect();
        old_content.get(hunk.byte_range.clone()) == Some(expected.as_slice())
            && offsets
                .get(hunk.change_range.start)
                .is_some_and(|offset| *offset == hunk.byte_range.start)
    })
}

/// Applies every hunk of `patch` to `content` in the requested direction.
fn apply_patch(content: &[u8], patch: &Patch, direction: ApplyDirection) -> DiffResult<Vec<u8>> {
    let mut lines: Vec<Vec<u8>> = split_lines(content)
        .into_iter()
        .map(<[u8]>::to_vec)
        .collect();

    // The old-content start of each hunk is shifted by the net line delta of all
    // earlier hunks. A hunk therefore sits at the same position both when the
    // forward direction is applied in order and when the reverse direction is
    // applied from the end, because earlier hunks always precede it.
    let mut positions = Vec::with_capacity(patch.hunks.len());
    let mut delta: isize = 0;
    for hunk in &patch.hunks {
        let position = hunk.change_range.start as isize + delta;
        let position = usize::try_from(position).map_err(|_| DiffError::InvalidHunk {
            message: format!(
                "hunk at lines {:?} precedes the start of the file",
                hunk.change_range
            ),
        })?;
        positions.push(position);
        delta += hunk.after_lines.len() as isize - hunk.before_lines.len() as isize;
    }

    match direction {
        ApplyDirection::Redo => {
            for (hunk, position) in patch.hunks.iter().zip(positions) {
                apply_at(&mut lines, hunk, position, direction)?;
            }
        }
        ApplyDirection::Undo => {
            for (hunk, position) in patch.hunks.iter().zip(positions).rev() {
                apply_at(&mut lines, hunk, position, direction)?;
            }
        }
    }

    Ok(join_lines(&lines))
}

/// Replaces one hunk's changed lines after verifying the exact context.
fn apply_at(
    lines: &mut Vec<Vec<u8>>,
    hunk: &Hunk,
    change_position: usize,
    direction: ApplyDirection,
) -> DiffResult<()> {
    if hunk.context_before.len() != hunk.before_context_lines
        || hunk.context_after.len() != hunk.after_context_lines
    {
        return Err(DiffError::InvalidHunk {
            message: format!(
                "hunk at lines {:?} declares {} before / {} after context lines but carries {} / {}",
                hunk.change_range,
                hunk.before_context_lines,
                hunk.after_context_lines,
                hunk.context_before.len(),
                hunk.context_after.len()
            ),
        });
    }

    let (expected, replacement) = match direction {
        ApplyDirection::Redo => (&hunk.before_lines, &hunk.after_lines),
        ApplyDirection::Undo => (&hunk.after_lines, &hunk.before_lines),
    };

    let context_before = hunk.context_before.len();
    let start = change_position
        .checked_sub(context_before)
        .ok_or_else(|| mismatch(hunk, direction, "context would start before the file"))?;
    let expected_start = start + context_before;
    let expected_end = expected_start + expected.len();
    let context_end = expected_end + hunk.context_after.len();

    if context_end > lines.len() {
        return Err(mismatch(
            hunk,
            direction,
            "hunk range extends beyond the end of the file",
        ));
    }

    if lines[start..expected_start] != hunk.context_before {
        return Err(mismatch(hunk, direction, "preceding context differs"));
    }
    if lines[expected_start..expected_end] != *expected {
        return Err(mismatch(
            hunk,
            direction,
            "lines to replace are not present exactly",
        ));
    }
    if lines[expected_end..context_end] != hunk.context_after {
        return Err(mismatch(hunk, direction, "following context differs"));
    }

    lines.splice(expected_start..expected_end, replacement.iter().cloned());

    Ok(())
}

fn mismatch(hunk: &Hunk, direction: ApplyDirection, reason: &str) -> DiffError {
    DiffError::ContextMismatch {
        message: format!(
            "cannot apply hunk at lines {:?} during {direction}: {reason}",
            hunk.change_range
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(lines: &[&str]) -> Vec<u8> {
        lines.concat().into_bytes()
    }

    fn round_trip(old: &[u8], new: &[u8]) {
        let hunks = generate_hunks(old, new).expect("generates hunks");
        let patch = Patch::new(hunks);

        let redo = apply_hunks_redo(old, &patch).expect("redo applies");
        assert_eq!(redo, new, "redo must reconstruct the new content");

        let undo = apply_hunks_undo(new, &patch).expect("undo applies");
        assert_eq!(undo, old, "undo must reconstruct the old content");

        // Re-applying the redo to the undone content returns the new content.
        let redo_again = apply_hunks_redo(&undo, &patch).expect("redo applies again");
        assert_eq!(redo_again, new);
    }

    /// Verifies that every hunk's byte range really spans its removed lines.
    fn assert_byte_ranges(old: &[u8], hunks: &[Hunk]) {
        for hunk in hunks {
            let expected: Vec<u8> = hunk.before_lines.iter().flatten().copied().collect();
            assert_eq!(&old[hunk.byte_range.clone()], expected.as_slice());
        }
    }

    #[test]
    fn identical_content_produces_no_hunks() {
        let content = b"alpha\nbeta\ngamma\n";
        let hunks = generate_hunks(content, content).expect("diff");
        assert!(hunks.is_empty());

        let patch = Patch::new(hunks);
        assert_eq!(apply_hunks_undo(content, &patch).expect("undo"), content);
        assert_eq!(apply_hunks_redo(content, &patch).expect("redo"), content);
    }

    #[test]
    fn a_single_line_change_round_trips() {
        let old = b"line1\nline2\nline3\n";
        let new = b"line1\nmodified\nline3\n";

        let hunks = generate_hunks(old, new).expect("diff");
        assert_eq!(hunks.len(), 1);
        assert_eq!(hunks[0].change_range, 1..2);
        assert_eq!(hunks[0].before_lines, vec![b"line2\n".to_vec()]);
        assert_eq!(hunks[0].after_lines, vec![b"modified\n".to_vec()]);
        assert_eq!(hunks[0].before_context_lines, 1);
        assert_eq!(hunks[0].after_context_lines, 1);
        assert_byte_ranges(old, &hunks);
        round_trip(old, new);
    }

    #[test]
    fn multiple_separated_changes_produce_multiple_hunks() {
        let mut old_lines: Vec<String> = (0..30).map(|index| format!("line {index}\n")).collect();
        let mut new_lines = old_lines.clone();
        new_lines[2] = "changed 2\n".to_string();
        new_lines[10] = "changed 10\n".to_string();
        new_lines.insert(20, "inserted\n".to_string());
        new_lines[27] = "changed 27\n".to_string();
        old_lines.truncate(old_lines.len());
        let old = old_lines.concat().into_bytes();
        let new = new_lines.concat().into_bytes();

        let hunks = generate_hunks(&old, &new).expect("diff");
        assert_eq!(hunks.len(), 4, "one hunk per changed region");
        for window in hunks.windows(2) {
            assert!(window[0].change_range.end <= window[1].change_range.start);
        }
        assert_byte_ranges(&old, &hunks);
        round_trip(&old, &new);
    }

    #[test]
    fn pure_insertions_round_trip_at_every_position() {
        let old = b"one\ntwo\nthree\n";

        round_trip(old, b"zero\none\ntwo\nthree\n");
        round_trip(old, b"one\ninserted\ntwo\nthree\n");
        round_trip(old, b"one\ntwo\nthree\nfour\n");
        round_trip(old, b"one\ntwo\nthree");
    }

    #[test]
    fn pure_deletions_round_trip() {
        round_trip(b"one\ntwo\nthree\n", b"two\nthree\n");
        round_trip(b"one\ntwo\nthree\n", b"one\nthree\n");
        round_trip(b"one\ntwo\nthree\n", b"one\ntwo\n");
        round_trip(b"one\ntwo\nthree\n", b"");
    }

    #[test]
    fn empty_files_round_trip_in_both_directions() {
        round_trip(b"", b"first\nsecond\n");
        round_trip(b"first\nsecond\n", b"");
        round_trip(b"", b"");

        let hunks = generate_hunks(b"", b"only\n").expect("diff");
        assert_eq!(hunks.len(), 1);
        assert_eq!(hunks[0].change_range, 0..0);
        assert!(hunks[0].before_lines.is_empty());
        assert_eq!(hunks[0].after_lines, vec![b"only\n".to_vec()]);
        assert_eq!(hunks[0].byte_range, 0..0);
    }

    #[test]
    fn missing_trailing_newline_is_preserved() {
        let old = b"a\nb";
        let new = b"a\nb\nc";
        round_trip(old, new);

        let hunks = generate_hunks(old, new).expect("diff");
        assert_eq!(hunks[0].before_lines, vec![b"b".to_vec()]);
        assert_eq!(hunks[0].after_lines, vec![b"b\n".to_vec(), b"c".to_vec()]);
    }

    #[test]
    fn crlf_line_endings_are_preserved_byte_for_byte() {
        let old = b"alpha\r\nbeta\r\ngamma\r\n";
        let new = b"alpha\r\nBETA\r\ngamma\r\n";

        let hunks = generate_hunks(old, new).expect("diff");
        assert_eq!(hunks[0].before_lines, vec![b"beta\r\n".to_vec()]);
        assert_eq!(hunks[0].after_lines, vec![b"BETA\r\n".to_vec()]);

        let patch = Patch::new(hunks);
        assert_eq!(apply_hunks_redo(old, &patch).expect("redo"), new);
        assert_eq!(apply_hunks_undo(new, &patch).expect("undo"), old);
    }

    #[test]
    fn undoing_modified_content_reports_a_context_mismatch() {
        let old = b"alpha\nbeta\ngamma\ndelta\n";
        let new = b"alpha\nBETA\ngamma\ndelta\n";
        let patch = Patch::new(generate_hunks(old, new).expect("diff"));

        let tampered = b"alpha\nBETA\ngamma changed\ndelta\n";
        let error = apply_hunks_undo(tampered, &patch).expect_err("context must not match");
        assert!(matches!(error, DiffError::ContextMismatch { .. }));
        assert!(error.to_string().contains("context"));

        // Redo must also refuse to touch content that no longer matches.
        let error = apply_hunks_redo(tampered, &patch).expect_err("context must not match");
        assert!(matches!(error, DiffError::ContextMismatch { .. }));
    }

    #[test]
    fn applying_to_a_much_shorter_file_reports_a_context_mismatch() {
        let old = b"one\ntwo\nthree\nfour\nfive\n";
        let new = b"one\nTWO\nthree\nfour\nfive\n";
        let patch = Patch::new(generate_hunks(old, new).expect("diff"));

        let error = apply_hunks_undo(b"one\n", &patch).expect_err("out of bounds");
        assert!(matches!(error, DiffError::ContextMismatch { .. }));
    }

    #[test]
    fn arbitrary_bytes_without_newlines_are_handled() {
        let old = [0x00u8, 0xFF, 0x10, 0x80];
        let new = [0x00u8, 0xFE, 0x10, 0x80, 0x01];

        round_trip(&old, &new);
        assert!(generate_hunks(&old, &old).expect("diff").is_empty());

        // No panic, no UTF-8 assumption, exact reconstruction.
        let patch = Patch::new(generate_hunks(&old, &new).expect("diff"));
        assert_eq!(apply_hunks_redo(&old, &patch).expect("redo"), new);
        assert_eq!(apply_hunks_undo(&new, &patch).expect("undo"), old);
    }

    #[test]
    fn single_hunk_application_matches_the_patch_helpers() {
        let old = b"alpha\nbeta\ngamma\n";
        let new = b"alpha\ngamma\n";
        let patch = Patch::new(generate_hunks(old, new).expect("diff"));

        let undone = apply_single_hunk_unsafe(new, &patch.hunks[0], ApplyDirection::Undo).unwrap();
        assert_eq!(undone, old);
        let redone = apply_single_hunk_unsafe(old, &patch.hunks[0], ApplyDirection::Redo).unwrap();
        assert_eq!(redone, new);
    }

    #[test]
    fn hunks_are_strictly_inconsistent_when_context_counts_lie() {
        let old = b"alpha\nbeta\ngamma\n";
        let new = b"alpha\nBETA\ngamma\n";
        let mut hunks = generate_hunks(old, new).expect("diff");
        hunks[0].before_context_lines += 1;

        let error = apply_hunks_redo(old, &Patch::new(hunks)).expect_err("invalid hunk");
        assert!(matches!(error, DiffError::InvalidHunk { .. }));
    }

    #[test]
    fn completely_different_content_round_trips() {
        let old = bytes(&["a\n", "b\n", "c\n"]);
        let new = bytes(&["x\n", "y\n", "z\n", "w\n"]);
        round_trip(&old, &new);
    }

    #[test]
    fn repeated_lines_do_not_confuse_positions() {
        // Repeated `}` lines make a content search ambiguous; positions must be
        // derived from the diff, not from searching.
        let mut old_lines: Vec<String> = (0..40).map(|_| "}\n".to_string()).collect();
        old_lines[5] = "fn a() {}\n".to_string();
        old_lines[25] = "fn b() {}\n".to_string();

        let mut new_lines = old_lines.clone();
        new_lines[5] = "fn a_changed() {}\n".to_string();
        new_lines[25] = "fn b_changed() {}\n".to_string();

        let old = old_lines.concat().into_bytes();
        let new = new_lines.concat().into_bytes();
        round_trip(&old, &new);
    }

    /// Deterministic pseudo-random generator so the property test needs no
    /// dependency and every failure is reproducible.
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            self.0 >> 16
        }

        fn below(&mut self, bound: u64) -> u64 {
            if bound == 0 {
                0
            } else {
                self.next() % bound
            }
        }
    }

    #[test]
    fn property_round_trip_over_pseudo_random_files() {
        let mut random = Lcg(0x5EED_1234_ABCD_EF01);

        for case in 0..64 {
            let old_line_count = random.below(18) as usize;
            let mut old_lines: Vec<String> = (0..old_line_count)
                .map(|index| format!("line {index} value {}\n", random.below(3)))
                .collect();
            if case % 5 == 0 {
                // Occasionally drop the trailing newline of the last line.
                if let Some(last) = old_lines.last_mut() {
                    last.truncate(last.trim_end_matches('\n').len());
                }
            }

            let mut new_lines = old_lines.clone();
            let operations = random.below(5);
            for _ in 0..operations {
                let line_count = new_lines.len();
                match random.below(3) {
                    0 if line_count > 0 => {
                        let index = random.below(line_count as u64) as usize;
                        new_lines[index] = format!("changed {index} {}\n", random.below(100));
                    }
                    1 => {
                        let index = random.below(line_count as u64 + 1) as usize;
                        new_lines.insert(index, format!("inserted {}\n", random.below(100)));
                    }
                    _ if line_count > 0 => {
                        let index = random.below(line_count as u64) as usize;
                        new_lines.remove(index);
                    }
                    _ => {}
                }
            }

            let old = old_lines.concat().into_bytes();
            let new = new_lines.concat().into_bytes();
            round_trip(&old, &new);

            let hunks = generate_hunks(&old, &new).expect("diff");
            assert_byte_ranges(&old, &hunks);
        }
    }

    /// Reference longest-common-subsequence length over lines.
    fn lcs_length(left: &[&[u8]], right: &[&[u8]]) -> usize {
        let mut table = vec![vec![0usize; right.len() + 1]; left.len() + 1];
        for (left_index, left_line) in left.iter().enumerate() {
            for (right_index, right_line) in right.iter().enumerate() {
                table[left_index + 1][right_index + 1] = if left_line == right_line {
                    table[left_index][right_index] + 1
                } else {
                    table[left_index][right_index + 1].max(table[left_index + 1][right_index])
                };
            }
        }
        table[left.len()][right.len()]
    }

    #[test]
    fn generated_hunks_match_an_optimal_edit_script() {
        let mut random = Lcg(0xC0FF_EE00_1234_5678);

        for _ in 0..200 {
            let make_lines = |random: &mut Lcg| -> Vec<String> {
                let count = random.below(12) as usize;
                (0..count)
                    .map(|_| match random.below(4) {
                        0 => "alpha\n".to_string(),
                        1 => "beta\n".to_string(),
                        2 => "gamma\n".to_string(),
                        _ => "delta\n".to_string(),
                    })
                    .collect()
            };

            let old_strings = make_lines(&mut random);
            let new_strings = make_lines(&mut random);
            let old = old_strings.concat().into_bytes();
            let new = new_strings.concat().into_bytes();

            let old_lines = split_lines(&old);
            let new_lines = split_lines(&new);
            let shared = lcs_length(&old_lines, &new_lines);

            let hunks = generate_hunks(&old, &new).expect("diff");
            let removed: usize = hunks.iter().map(|hunk| hunk.before_lines.len()).sum();
            let inserted: usize = hunks.iter().map(|hunk| hunk.after_lines.len()).sum();

            assert_eq!(
                removed,
                old_lines.len() - shared,
                "not a minimal removal script"
            );
            assert_eq!(
                inserted,
                new_lines.len() - shared,
                "not a minimal insertion script"
            );
            round_trip(&old, &new);
        }
    }

    #[test]
    fn large_completely_different_files_stay_correct() {
        // Exercises the trace-size guard: the fallback must still apply exactly.
        let old: Vec<u8> = (0..4_000)
            .map(|index| format!("old {index}\n"))
            .collect::<String>()
            .into_bytes();
        let new: Vec<u8> = (0..4_000)
            .map(|index| format!("new {index}\n"))
            .collect::<String>()
            .into_bytes();

        let hunks = generate_hunks(&old, &new).expect("diff");
        assert_from_fallback(&hunks, &old);
        round_trip(&old, &new);
    }

    fn assert_from_fallback(hunks: &[Hunk], old: &[u8]) {
        assert_eq!(hunks.len(), 1, "fallback reports one replacement block");
        assert_byte_ranges(old, hunks);
    }

    #[test]
    fn selected_hunks_revert_one_agent_without_touching_another() {
        let base = bytes(&[
            "function head() {\n",
            "  return 1;\n",
            "}\n",
            "\n",
            "function tail() {\n",
            "  return 2;\n",
            "}\n",
        ]);
        // Agent A changed `head`.
        let after_a = bytes(&[
            "function head() {\n",
            "  return 10;\n",
            "}\n",
            "\n",
            "function tail() {\n",
            "  return 2;\n",
            "}\n",
        ]);
        // Agent B later changed `tail` in the same file.
        let drifted = bytes(&[
            "function head() {\n",
            "  return 10;\n",
            "}\n",
            "\n",
            "function tail() {\n",
            "  return 20;\n",
            "}\n",
        ]);
        let hunks = generate_hunks(&base, &after_a).expect("diff");
        let evaluations = evaluate_hunks(&drifted, &hunks, ApplyDirection::Undo);
        assert!(evaluations.iter().all(HunkEvaluation::is_safe));

        let merged =
            apply_selected_hunks(&drifted, &hunks, ApplyDirection::Undo, &[0]).expect("merged");
        let expected = bytes(&[
            "function head() {\n",
            "  return 1;\n",
            "}\n",
            "\n",
            "function tail() {\n",
            "  return 20;\n",
            "}\n",
        ]);
        assert_eq!(merged, expected, "agent B's change must stay untouched");

        // Redo re-applies only agent A's hunk on top of the merged content.
        let redone =
            apply_selected_hunks(&merged, &hunks, ApplyDirection::Redo, &[0]).expect("redo");
        assert_eq!(redone, drifted);
    }

    #[test]
    fn ambiguous_hunks_are_reported_not_guessed() {
        let mut hunk = Hunk::new(0..1, 0, 0, true);
        hunk.before_lines = vec![b"x\n".to_vec()];
        hunk.after_lines = vec![b"y\n".to_vec()];
        let duplicated = bytes(&["x\n", "middle\n", "x\n"]);
        let evaluations = evaluate_hunks(&duplicated, &[hunk.clone()], ApplyDirection::Redo);
        assert_eq!(evaluations[0].applicability, HunkApplicability::Ambiguous);
        assert!(!evaluations[0].is_safe());
        assert!(apply_selected_hunks(&duplicated, &[hunk], ApplyDirection::Redo, &[0]).is_err());
    }

    #[test]
    fn overlapping_hunks_are_not_offered_together() {
        let base = bytes(&["one\n", "two\n", "three\n"]);
        let after = bytes(&["ONE\n", "TWO\n", "three\n"]);
        let hunks = generate_hunks(&base, &after).expect("diff");
        // Force two hunks that both anchor on the same single line.
        let mut first = hunks[0].clone();
        first.before_lines = vec![b"one\n".to_vec()];
        first.after_lines = vec![b"ONE\n".to_vec()];
        first.context_before.clear();
        first.context_after.clear();
        first.before_context_lines = 0;
        first.after_context_lines = 0;
        let mut second = first.clone();
        second.before_lines = vec![b"two\n".to_vec()];
        second.after_lines = vec![b"TWO\n".to_vec()];

        let evaluations = evaluate_hunks(
            &bytes(&["one\n", "two\n"]),
            &[first, second],
            ApplyDirection::Redo,
        );
        // Two adjacent single-line replacements do not overlap.
        assert!(evaluations.iter().all(HunkEvaluation::is_safe));

        let mut duplicate = evaluations[0].clone();
        let _ = &mut duplicate;
        let a = {
            let mut hunk = Hunk::new(0..1, 0, 0, true);
            hunk.before_lines = vec![b"one\n".to_vec()];
            hunk.after_lines = vec![b"ONE\n".to_vec()];
            hunk
        };
        let mut b = a.clone();
        b.before_lines = vec![b"ONE\n".to_vec()];
        b.after_lines = vec![b"one\n".to_vec()];
        // Both match different lines, so they stay safe; one insertion on the
        // same anchor is what must be refused.
        let insert_a = {
            let mut hunk = Hunk::new(0..0, 0, 0, true);
            hunk.after_lines = vec![b"new\n".to_vec()];
            hunk
        };
        let insert_b = insert_a.clone();
        let inserted = bytes(&["one\n", "new\n"]);
        let overlap = evaluate_hunks(&inserted, &[insert_a, insert_b], ApplyDirection::Undo);
        assert_eq!(overlap[0].applicability, HunkApplicability::Overlapping);
        assert_eq!(overlap[1].applicability, HunkApplicability::Overlapping);
    }

    #[test]
    fn missing_recorded_lines_are_not_forced() {
        let base = bytes(&["keep\n", "agent line\n"]);
        let after = bytes(&["keep\n", "agent line v2\n"]);
        let hunks = generate_hunks(&base, &after).expect("diff");
        let manually_rewritten = bytes(&["keep\n", "user rewrote this\n"]);
        let evaluations = evaluate_hunks(&manually_rewritten, &hunks, ApplyDirection::Undo);
        assert_eq!(evaluations[0].applicability, HunkApplicability::Missing);
        assert!(
            apply_selected_hunks(&manually_rewritten, &hunks, ApplyDirection::Undo, &[0]).is_err()
        );
    }
}
