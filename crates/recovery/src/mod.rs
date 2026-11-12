// Recovery Engine module modifications are in the individual files above.
// This file re-exports the public API.

pub use crate::errors::RecoveryError;
pub use crate::apply_result::RecoveryEngineError;
pub use crate::journal::RecoveryJournal;
pub use crate::selection::Selection;
pub use crate::undo_plan::{ConflictOption, ConflictInfo, FileAction, FileActionType, PlanFingerprint, UndoPlan};
pub use apply_result::{ApplyResult, FileApplyResult}