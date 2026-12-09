//! The log's `scene` lines: what changed in the scene, in the keys of the
//! scene text (`crate::scene_diff`), so that the AI assistant reading the
//! log (`recent_log`) sees what the user did and whether it is calculated:
//!
//! * `changed in the window, not calculated yet: de_stop = 2.5 (was 1)`
//!   a second after the user stops editing (any window: the scene the
//!   forms give, compared with the one before);
//! * `calculated (History: …); since the last calculation: …` on
//!   Calculate 3D;
//! * `opened …` when a parameter file is opened;
//! * `changed by the AI assistant: …` for the assistant's own changes.

use super::{Mb3d, Ui};
use crate::scene::Scene;
use crate::scene_diff::{changes, line};
use std::path::Path;
use std::time::{Duration, Instant};

/// How long after the last edit the line is written.
const QUIET: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct State {
    /// the forms' scene the last line (or the start) described
    seen: Option<Scene>,
    /// the scene of the last calculation, or the file opened since
    base: Option<Scene>,
    /// the user changed something at this time (not described yet)
    dirty: Option<Instant>,
}

/// The scene the forms describe now (the current scene stays as it is).
pub fn forms_scene(app: &mut Mb3d, ui: &mut Ui) -> Scene {
    let saved = app.scene.clone();
    app.make_scene(ui);
    std::mem::replace(&mut app.scene, saved)
}

/// The user used a control.
pub fn touched(app: &mut Mb3d) {
    app.scene_log.dirty = Some(Instant::now());
}

/// The idle work: a line once the user stopped editing.
pub fn idle(app: &mut Mb3d, ui: &mut Ui) {
    if app.scene_log.seen.is_none() {
        let sc = forms_scene(app, ui);
        app.scene_log.base.get_or_insert_with(|| sc.clone());
        app.scene_log.seen = Some(sc);
        return;
    }
    if app.scene_log.dirty.is_none_or(|t| t.elapsed() <= QUIET) {
        return;
    }
    app.scene_log.dirty = None;
    let sc = forms_scene(app, ui);
    let ch = app.scene_log.seen.as_ref().map(|s| changes(s, &sc)).unwrap_or_default();
    if !ch.is_empty() {
        crate::log::info("scene", &format!("changed in the window, not calculated yet: {}", line(&ch)));
    }
    app.scene_log.seen = Some(sc);
}

/// What changed in the window since the last calculation (or the file
/// opened), for the assistant's `window` scene.
pub fn not_calculated(app: &Mb3d, now: &Scene) -> Vec<String> {
    app.scene_log.base.as_ref().map(|b| changes(b, now)).unwrap_or_default()
}

/// Calculate 3D with the current scene (`history`: its History file).
pub fn calculated(app: &mut Mb3d, history: Option<&Path>) {
    let sc = app.scene.clone();
    let at = history.map(|p| format!(" (History: {})", p.display())).unwrap_or_default();
    let ch = app.scene_log.base.as_ref().map(|b| changes(b, &sc)).unwrap_or_default();
    let what = if ch.is_empty() { "; nothing changed since the last calculation".to_string() } else { format!("; since the last calculation: {}", line(&ch)) };
    crate::log::info("scene", &format!("calculated{at}{what}"));
    app.scene_log.base = Some(sc.clone());
    app.scene_log.seen = Some(sc);
    app.scene_log.dirty = None;
}

/// A parameter file opened as the current scene.
pub fn opened(app: &mut Mb3d, path: &Path) {
    crate::log::info("scene", &format!("opened {}", path.display()));
    app.scene_log.base = Some(app.scene.clone());
    app.scene_log.seen = Some(app.scene.clone());
    app.scene_log.dirty = None;
}

/// The assistant changed the forms from `before` to `after` (and the
/// window calculates them when `calculated`; else they wait, as the
/// picture panel's live changes do).
pub fn by_assistant(app: &mut Mb3d, before: &Scene, after: &Scene, calculated: bool) {
    let ch = changes(before, after);
    if !ch.is_empty() {
        let how = if calculated { "changed by the AI assistant" } else { "changed from Claude's picture panel, not calculated yet" };
        crate::log::info("scene", &format!("{how}: {}", line(&ch)));
    }
    app.scene_log.seen = Some(after.clone());
    app.scene_log.dirty = None;
}
