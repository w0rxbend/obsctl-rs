//! The scene-profile editor: a modal for choosing which scenes a named
//! profile hides. Its transitions take a [`SceneCatalog`] borrowed from the
//! snapshot, so the editor is testable without a `TuiModel`.

mod catalog;
mod cycle;
mod editor;
mod naming;
mod rows;

pub use catalog::SceneCatalog;
pub use cycle::{SceneProfileCycle, next as next_cycle};
pub use editor::{SceneProfileEditor, SceneProfileNameError, SceneProfileSave, SceneProfileStage};
pub use rows::{SceneProfileRow, SceneProfileRowKind};

#[cfg(test)]
mod tests;
