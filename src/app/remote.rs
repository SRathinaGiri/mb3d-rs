//! The window's side of `crate::remote`: the idle work takes a request of
//! the AI assistant's `navigator` tool, drives the Navigator (or the main
//! window's Calculate 3D) and answers once the picture is calculated.

use super::{Mb3d, Ui};
use crate::remote::{answer, folder, next_request, Action, PICTURE_WAIT};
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

#[derive(Default)]
pub struct State {
    last: Option<Instant>,
    pending: Option<Pending>,
}

/// The idle work: a new request taken, a running one carried on.
pub fn idle(app: &mut Mb3d, ui: &mut Ui) {
    if app.remote.last.is_some_and(|t| t.elapsed() < POLL) {
        return;
    }
    app.remote.last = Some(Instant::now());
    if app.remote.pending.is_none() {
        let Some((id, req)) = next_request(&folder()) else { return };
        if app.ini.get_extra("AiWindowControl") == Some("0") {
            answer(&id, Err("the program's window does not take requests from the AI assistant (AiWindowControl=0 in its ini file)".into()), None);
            return;
        }
        match Action::parse(&req) {
            Ok(Action::Scene) => {
                answer(&id, save_scene(app, ui), None);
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
        let needs_navi = !matches!(action, Action::Calculate | Action::Load { .. });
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
    let calculating = if matches!(action, Action::Calculate | Action::Load { .. }) {
        app.eng.running() || app.main.calculating || app.eng.0.out.lock().unwrap().finished == finished_before
    } else {
        app.navi.eng.running()
    };
    if calculating && since.elapsed() < PICTURE_WAIT {
        return;
    }
    let p = app.remote.pending.take().unwrap();
    let pic = if matches!(action, Action::Calculate | Action::Load { .. }) { main_picture(app) } else { super::navi_form::remote_picture(app) };
    let mut text = p.text;
    if calculating {
        text.push_str("\n(the picture was still being calculated after a minute; this is how far it got)");
    }
    answer(&p.id, Ok(text), pic);
}

/// `Action::Scene`: the forms' scene (as Calculate 3D would take it) saved
/// as the window file; the current scene stays as it is.
fn save_scene(app: &mut Mb3d, ui: &mut Ui) -> Result<String, String> {
    let saved = app.scene.clone();
    app.make_scene(ui);
    let sc = std::mem::replace(&mut app.scene, saved);
    let p = crate::remote::window_file();
    std::fs::create_dir_all(folder()).map_err(|e| format!("{}: {e}", folder().display()))?;
    std::fs::write(&p, crate::m3p::write(&sc)).map_err(|e| format!("{}: {e}", p.display()))?;
    crate::log::info("mcp", &format!("window scene saved for the assistant: {}", p.display()));
    Ok(p.display().to_string())
}

fn main_picture(app: &Mb3d) -> Option<(Vec<u8>, usize, usize)> {
    let o = app.eng.0.out.lock().unwrap();
    o.rgb.as_ref().map(|r| ((**r).clone(), o.w, o.h))
}

