//! The window's side of `crate::remote`: the idle work takes a request of
//! the AI assistant's `navigator` tool, drives the Navigator (or the main
//! window's Calculate 3D) and answers once the picture is calculated.

use super::{Mb3d, Ui};
use crate::remote::{answer, folder, next_request, Action, WindowState, HEARTBEAT, PICTURE_WAIT};
use std::time::{Duration, Instant};

const NAVI: &str = "FNavigator";
/// How often the folder is looked at.
const POLL: Duration = Duration::from_millis(200);

struct Pending {
    id: String,
    action: Action,
    /// the action was carried out (the Navigator had to open first)
    done: bool,
    text: String,
    since: Instant,
    /// Calculate: the main window's count of finished jobs before the click
    /// (the click is handled after this idle work: the answer waits for
    /// the next job to end, not for the engine to be idle)
    finished: u64,
}

/// How often the window's scene is looked at for its state file.
const LOOK: Duration = Duration::from_millis(600);

#[derive(Default)]
pub struct State {
    last: Option<Instant>,
    pending: Option<Pending>,
    /// the state file: when the scene was last looked at, what was
    /// written last and when
    looked: Option<Instant>,
    written: Option<(Instant, String, bool, bool)>,
}

impl Drop for State {
    fn drop(&mut self) {
        if self.written.is_some() {
            crate::remote::unpublish();
        }
    }
}

/// The window's state file (`remote::WindowState`) kept current: written
/// when the scene's fingerprint or the calculating changes, and every
/// `HEARTBEAT` as the sign that the window is open.
fn publish(app: &mut Mb3d, ui: &mut Ui) {
    if app.remote.looked.is_some_and(|t| t.elapsed() < LOOK) {
        return;
    }
    app.remote.looked = Some(Instant::now());
    let print = crate::scene_diff::fingerprint(&super::scene_log::forms_scene(app, ui));
    let calculating = app.main.calculating || app.eng.running();
    let control = app.ini.get_extra("AiWindowControl") != Some("0");
    let same = app.remote.written.as_ref().is_some_and(|(t, p, c, k)| t.elapsed() < HEARTBEAT && *p == print && *c == calculating && *k == control);
    if same {
        return;
    }
    if app.remote.written.as_ref().is_none_or(|(t, ..)| t.elapsed() >= HEARTBEAT) {
        crate::remote::sweep(&folder());
    }
    WindowState::new(print.clone(), calculating, control).publish(&folder());
    app.remote.written = Some((Instant::now(), print, calculating, control));
}

/// The idle work: a new request taken, a running one carried on.
pub fn idle(app: &mut Mb3d, ui: &mut Ui) {
    if app.remote.last.is_some_and(|t| t.elapsed() < POLL) {
        return;
    }
    app.remote.last = Some(Instant::now());
    publish(app, ui);
    if app.remote.pending.is_none() {
        let Some((id, req)) = next_request(&folder()) else { return };
        if app.ini.get_extra("AiWindowControl") == Some("0") {
            answer(&id, Err(crate::remote::NO_CONTROL.into()), None);
            return;
        }
        match Action::parse(&req) {
            Ok(Action::Scene) => {
                answer(&id, save_scene(app, ui), None);
                return;
            }
            // (the panel's questions and live changes: answered at once,
            // nothing to wait for)
            Ok(Action::State) => {
                let sc = super::scene_log::forms_scene(app, ui);
                answer(&id, Ok(crate::scene_diff::fingerprint(&sc)), None);
                return;
            }
            Ok(Action::Apply { changes, calculate: false }) => {
                answer(&id, apply(app, ui, &changes, false), None);
                return;
            }
            Ok(action) => {
                crate::log::info("mcp", &format!("window request {}", req.to_json()));
                app.remote.pending = Some(Pending { id, action, done: false, text: String::new(), since: Instant::now(), finished: 0 });
            }
            Err(e) => {
                answer(&id, Err(e), None);
                return;
            }
        }
    }
    step(app, ui);
}

/// Carries the pending request on: opens the Navigator, acts, and answers
/// once its picture is calculated.
fn step(app: &mut Mb3d, ui: &mut Ui) {
    let Some(p) = app.remote.pending.as_ref() else { return };
    let (id, action, done, since) = (p.id.clone(), p.action.clone(), p.done, p.since);
    if !done {
        let needs_navi = !matches!(action, Action::Calculate | Action::Load { .. } | Action::Apply { .. });
        if needs_navi && !ui.showing(NAVI) {
            // FormShow takes the main window's view and starts its picture
            ui.show(NAVI);
            return;
        }
        if needs_navi && app.navi.first {
            return;
        }
        let before = app.eng.0.out.lock().unwrap().finished;
        let r = super::navi_form::remote(app, ui, &action);
        match r {
            Ok(text) => {
                let p = app.remote.pending.as_mut().unwrap();
                p.done = true;
                p.text = text;
                p.finished = before;
            }
            Err(e) => {
                app.remote.pending = None;
                answer(&id, Err(e), None);
                return;
            }
        }
    }
    // the answer once the picture is there
    let finished_before = app.remote.pending.as_ref().map_or(0, |p| p.finished);
    let calculating = if matches!(action, Action::Calculate | Action::Load { .. } | Action::Apply { .. }) {
        app.eng.running() || app.main.calculating || app.eng.0.out.lock().unwrap().finished == finished_before
    } else {
        app.navi.eng.running()
    };
    if calculating && since.elapsed() < PICTURE_WAIT {
        return;
    }
    let p = app.remote.pending.take().unwrap();
    let pic = if matches!(action, Action::Calculate | Action::Load { .. } | Action::Apply { .. }) { main_picture(app) } else { super::navi_form::remote_picture(app) };
    let mut text = p.text;
    if calculating {
        text.push_str("\n(the picture was still being calculated after a minute; this is how far it got)");
    }
    answer(&p.id, Ok(text), pic);
}

/// `Action::Scene`: the forms' scene (as Calculate 3D would take it) saved
/// as the window file; the current scene stays as it is.
/// The answer: the file's path on the first line, then what in it is not
/// calculated yet.
fn save_scene(app: &mut Mb3d, ui: &mut Ui) -> Result<String, String> {
    let sc = super::scene_log::forms_scene(app, ui);
    let p = crate::remote::window_file();
    std::fs::create_dir_all(folder()).map_err(|e| format!("{}: {e}", folder().display()))?;
    std::fs::write(&p, crate::m3p::write(&sc)).map_err(|e| format!("{}: {e}", p.display()))?;
    crate::log::info("mcp", &format!("window scene saved for the assistant: {}", p.display()));
    let ch = super::scene_log::not_calculated(app, &sc);
    let mut t = p.display().to_string();
    if ch.is_empty() {
        t.push_str("\nNothing changed in the window since its last calculation (or the file opened).");
    } else {
        t.push_str("\nChanged in the window since its last calculation, not calculated yet:");
        for c in ch {
            t.push_str(&format!("\n  {c}"));
        }
    }
    if app.main.calculating || app.eng.running() {
        t.push_str("\nThe window is calculating a picture now.");
    }
    Ok(t)
}

/// `Action::Apply`: the changes put into the forms (with the scene they
/// give now, also what the user changed and did not calculate), logged as
/// the assistant's, then Calculate 3D.
///
/// Without `calculate` (the picture panel's sliders, live): only the
/// fields, also while a picture is calculated; the answer is the
/// fingerprint of the window's scene after it.
pub fn apply(app: &mut Mb3d, ui: &mut Ui, changes: &str, calculate: bool) -> Result<String, String> {
    crate::remote::applicable(changes)?;
    if calculate && (app.main.calculating || app.eng.running()) {
        return Err("the window is calculating a picture: wait until it is done, or ask the user to stop it".into());
    }
    let before = super::scene_log::forms_scene(app, ui);
    let after = before.clone().apply(changes)?;
    let ch = crate::scene_diff::changes(&before, &after);
    if ch.is_empty() {
        if !calculate {
            return Ok(crate::scene_diff::fingerprint(&before));
        }
        return Err("these changes change nothing in the window's scene (check the keys with describe_scene)".into());
    }
    let current = std::mem::replace(&mut app.scene, after.clone());
    app.scene_to_forms(ui);
    super::scene_log::by_assistant(app, &before, &after, calculate);
    if !calculate {
        // only the fields, as when the user types into them: the current
        // scene (the one calculated, or being calculated) stays until
        // Calculate 3D
        app.scene = current;
        // what has no field in the windows (ground, Droste, ...) is kept in
        // the scene itself, as the Droste window does: the rest of the
        // changes put there
        let mut now = super::scene_log::forms_scene(app, ui);
        if let Ok(rest) = crate::scene_diff::assignments(&now, &after) {
            if !rest.is_empty() {
                if let Ok(sc) = app.scene.clone().apply(&rest) {
                    app.scene = sc;
                    now = super::scene_log::forms_scene(app, ui);
                }
            }
        }
        // lights and colours repaint the picture at once, as a change in
        // the Lighting window does (the rest waits for Calculate 3D)
        if lighting_only(&before, &after) {
            super::light_form::trigger_repaint(app, ui);
            now = super::scene_log::forms_scene(app, ui);
        }
        return Ok(crate::scene_diff::fingerprint(&now));
    }
    ui.click(super::MAIN, "Button2");
    Ok(format!(
        "Put into the program's window, which calculates it now (its undo button goes back):\n  {}",
        ch.join("\n  ")
    ))
}

/// Whether `after` differs from `before` only in the lighting (lights,
/// colours, fog, ambient), which the window repaints without calculating.
fn lighting_only(before: &crate::scene::Scene, after: &crate::scene::Scene) -> bool {
    let mut t = after.clone();
    t.lighting = before.lighting.clone();
    t.to_text() == before.to_text()
}

fn main_picture(app: &Mb3d) -> Option<(Vec<u8>, usize, usize)> {
    let o = app.eng.0.out.lock().unwrap();
    o.rgb.as_ref().map(|r| ((**r).clone(), o.w, o.h))
}

