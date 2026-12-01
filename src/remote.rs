//! The open window driven by an AI assistant (the window's side is
//! `app::remote`) (`crate::mcp`'s `window`
//! tool): the assistant's `mb3d mcp` process writes a request file into
//! the `Remote` folder of the data folder, the window's idle work picks it
//! up, drives the Navigator and writes the answer with the Navigator's new
//! view as a PNG next to it.  Nothing listens on a network; only files in
//! the user's own data folder are read, and only the few Navigator actions
//! below can be asked for (no paths, no settings files).  `AiWindowControl=0`
//! in the ini file switches it off.

use crate::json::{self, obj, s, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// A request older than this is left over from an earlier session.
const STALE: Duration = Duration::from_secs(30);
/// The longest an answer waits for the Navigator's picture.
pub const PICTURE_WAIT: Duration = Duration::from_secs(60);

/// The window counts as open while its state file is younger than this
/// (it writes it anew every `HEARTBEAT`).
const ALIVE: Duration = Duration::from_secs(8);
pub const HEARTBEAT: Duration = Duration::from_secs(2);
/// An open window that does not take a request for this long is busy
/// (a dialog open, the window dragged on Windows).
const BUSY_WAIT: Duration = Duration::from_secs(30);
/// Answers nobody read and other leftovers go after this.
const LEFTOVER: Duration = Duration::from_secs(300);

/// The folder both sides use.
pub fn folder() -> PathBuf {
    crate::appdirs::data_folder().join("Remote")
}

/// What the open window says about itself, written by it into
/// `state.json` of the folder whenever it changes and every `HEARTBEAT`:
/// the assistant's side reads the file instead of asking (the picture
/// panel looks every second).
#[derive(Clone, Debug, PartialEq)]
pub struct WindowState {
    /// `scene_diff::fingerprint` of the scene its fields give now
    pub fingerprint: String,
    /// a picture is being calculated
    pub calculating: bool,
    /// it takes requests (`AiWindowControl` is not 0)
    pub control: bool,
    /// when it was written (seconds since 1970)
    pub time: u64,
    pub pid: u32,
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs()
}

impl WindowState {
    pub fn new(fingerprint: String, calculating: bool, control: bool) -> WindowState {
        WindowState { fingerprint, calculating, control, time: now_secs(), pid: std::process::id() }
    }

    /// The window wrote it lately: it is open.
    pub fn alive(&self) -> bool {
        now_secs().saturating_sub(self.time) <= ALIVE.as_secs()
    }

    /// Written into `dir` (a temporary file renamed: never half read).
    pub fn publish(&self, dir: &Path) {
        let v = obj([
            ("fingerprint", s(self.fingerprint.as_str())),
            ("calculating", Value::Bool(self.calculating)),
            ("control", Value::Bool(self.control)),
            ("time", Value::Num(self.time as f64)),
            ("pid", Value::Num(self.pid as f64)),
        ]);
        if std::fs::create_dir_all(dir).is_err() {
            return;
        }
        let tmp = dir.join("state.tmp");
        if std::fs::write(&tmp, v.to_json()).is_ok() {
            let _ = std::fs::rename(&tmp, dir.join("state.json"));
        }
    }

    pub fn read(dir: &Path) -> Option<WindowState> {
        let v = json::parse(&std::fs::read_to_string(dir.join("state.json")).ok()?).ok()?;
        Some(WindowState {
            fingerprint: v.get("fingerprint")?.as_str()?.to_string(),
            calculating: v.get("calculating").and_then(Value::as_bool).unwrap_or(false),
            control: v.get("control").and_then(Value::as_bool).unwrap_or(true),
            time: v.get("time")?.as_f64()? as u64,
            pid: v.get("pid").and_then(Value::as_f64).unwrap_or(0.0) as u32,
        })
    }
}

/// The open window's state, or why there is none (the same words as a
/// request nobody takes).
pub fn window_state() -> Result<WindowState, String> {
    match WindowState::read(&folder()) {
        Some(st) if st.alive() && !st.control => Err(NO_CONTROL.into()),
        Some(st) if st.alive() => Ok(st),
        _ => Err(NOT_OPEN.into()),
    }
}

pub const NOT_OPEN: &str = "the Mandelbulb3D window is not open (start the program; the Navigator is opened for you)";
pub const NO_CONTROL: &str = "the program's window does not take requests from the AI assistant (AiWindowControl=0 in its ini file)";

/// The window closes: its state file goes (when it is this window's).
pub fn unpublish() {
    let dir = folder();
    if WindowState::read(&dir).is_some_and(|st| st.pid == std::process::id()) {
        let _ = std::fs::remove_file(dir.join("state.json"));
    }
}

/// Answers nobody waited for and other leftovers of the folder removed.
pub fn sweep(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for p in rd.flatten().map(|e| e.path()) {
        let ext = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        if !["res", "jpg", "tmp"].contains(&ext.as_str()) {
            continue;
        }
        let old = std::fs::metadata(&p).and_then(|m| m.modified()).ok().and_then(|t| SystemTime::now().duration_since(t).ok()).is_some_and(|d| d > LEFTOVER);
        if old {
            let _ = std::fs::remove_file(&p);
        }
    }
}

/// One asked-for action.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// the Navigator open with the main window's view (if it is not open)
    Open,
    /// the Navigator's view taken from the main window again
    Reset,
    /// slide: forward, back, left, right, up, down; steps of the
    /// Navigator's step width, `fine` an eighth of it
    Move { dir: String, steps: u32, fine: bool },
    /// look: left, right, up, down, roll_left, roll_right, by `degrees`
    /// (the Navigator's angle when None)
    Turn { dir: String, degrees: Option<f64> },
    /// only the picture and the position
    Look,
    /// the Navigator's view into the main window ("View to main")
    ToMain,
    /// the main window calculates its picture ("Calculate 3D")
    Calculate,
    /// a parameter file opened in the main window (as the Open dialog
    /// does; the scene open before stays in the History) and calculated
    Load { file: PathBuf },
    /// the scene as the window's fields have it now (also what is not
    /// calculated yet) saved as `window_file()`; nothing is changed
    Scene,
    /// `key = value` lines (as `change_scene` takes them) put into the
    /// window's fields, then Calculate 3D when `calculate`
    Apply { changes: String, calculate: bool },
    /// only the fingerprint of the window's scene (`scene_diff::fingerprint`
    /// of what its fields give now): the picture panel's look for changes
    State,
}

/// The keys `Apply` refuses: they name files (the window opens only what
/// the user chose).
const FILE_KEYS: [&str; 2] = ["background_image", "background"];

/// `Apply`'s changes checked: not empty, not huge, no file names.
pub fn applicable(changes: &str) -> Result<(), String> {
    if changes.trim().is_empty() {
        return Err("apply needs `changes`: key = value lines".into());
    }
    if changes.len() > 20_000 {
        return Err("the changes are too long for the window".into());
    }
    for l in changes.lines() {
        let k = l.split_once('=').map(|(k, _)| k.trim().to_ascii_lowercase()).unwrap_or_default();
        if FILE_KEYS.contains(&k.as_str()) {
            return Err(format!("{k} names a file: the window does not take it from the assistant (use change_scene and render)"));
        }
    }
    Ok(())
}

/// Where the window saves its scene for `Action::Scene` (the request
/// names no path: always this file, written anew each time).
pub fn window_file() -> PathBuf {
    folder().join("window.m3p")
}

/// The files `Load` opens: parameter files only (no animations, no big
/// render projects, nothing the program would run).
pub fn loadable(file: &Path) -> Result<(), String> {
    let ext = file.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if !["m3p", "m3i", "m3s"].contains(&ext.as_str()) {
        return Err(format!("{}: only parameter files (.m3p, .m3i, .m3s) open in the window", file.display()));
    }
    if !file.is_file() {
        return Err(format!("{}: no such file", file.display()));
    }
    Ok(())
}

impl Action {
    pub fn parse(v: &Value) -> Result<Action, String> {
        let a = v.get("action").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
        let dir = v.get("direction").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase().replace([' ', '-'], "_");
        Ok(match a.as_str() {
            "open" => Action::Open,
            "reset" => Action::Reset,
            "look" | "show" | "picture" => Action::Look,
            "to_main" | "view_to_main" => Action::ToMain,
            "calculate" | "render" => Action::Calculate,
            "scene" | "current" => Action::Scene,
            "apply" | "set" => {
                let changes = v.get("changes").and_then(Value::as_str).unwrap_or("").to_string();
                applicable(&changes)?;
                let calculate = v.get("calculate").and_then(Value::as_bool).unwrap_or(true);
                Action::Apply { changes, calculate }
            }
            "state" => Action::State,
            "load" | "open_file" => {
                let file = PathBuf::from(v.get("file").and_then(Value::as_str).unwrap_or("").trim());
                loadable(&file)?;
                Action::Load { file }
            }
            "move" | "slide" => {
                if move_code(&dir).is_none() {
                    return Err(format!("move needs direction forward, back, left, right, up or down (not '{dir}')"));
                }
                let steps = v.get("steps").and_then(Value::as_f64).unwrap_or(1.0).round().clamp(1.0, 50.0) as u32;
                let fine = v.get("fine").and_then(Value::as_bool).unwrap_or(false);
                Action::Move { dir, steps, fine }
            }
            "turn" | "rotate" => {
                if turn_code(&dir).is_none() {
                    return Err(format!("turn needs direction left, right, up, down, roll_left or roll_right (not '{dir}')"));
                }
                let degrees = v.get("degrees").and_then(Value::as_f64).filter(|d| d.is_finite()).map(|d| d.clamp(-360.0, 360.0));
                Action::Turn { dir, degrees }
            }
            "" => return Err("action is missing".into()),
            other => return Err(format!("unknown action '{other}' (open, move, turn, look, reset, to_main, calculate, load, scene, apply, state)")),
        })
    }

    /// The request's JSON (the MCP side writes it).
    pub fn to_json(&self) -> Value {
        match self {
            Action::Open => obj([("action", s("open"))]),
            Action::Reset => obj([("action", s("reset"))]),
            Action::Look => obj([("action", s("look"))]),
            Action::ToMain => obj([("action", s("to_main"))]),
            Action::Calculate => obj([("action", s("calculate"))]),
            Action::Scene => obj([("action", s("scene"))]),
            Action::Apply { changes, calculate } => obj([("action", s("apply")), ("changes", s(changes.as_str())), ("calculate", Value::Bool(*calculate))]),
            Action::State => obj([("action", s("state"))]),
            Action::Load { file } => obj([("action", s("load")), ("file", s(file.display().to_string()))]),
            Action::Move { dir, steps, fine } => {
                obj([("action", s("move")), ("direction", s(dir.as_str())), ("steps", Value::Num(*steps as f64)), ("fine", Value::Bool(*fine))])
            }
            Action::Turn { dir, degrees } => match degrees {
                Some(d) => obj([("action", s("turn")), ("direction", s(dir.as_str())), ("degrees", Value::Num(*d))]),
                None => obj([("action", s("turn")), ("direction", s(dir.as_str()))]),
            },
        }
    }
}

/// The Navigator's slide codes (its keys W S A D E C).
pub fn move_code(dir: &str) -> Option<i64> {
    Some(match dir {
        "forward" | "forwards" | "ahead" | "in" => 5,
        "back" | "backward" | "backwards" | "out" => 6,
        "left" => 3,
        "right" => 4,
        "up" => 1,
        "down" => 2,
        _ => return None,
    })
}

/// The Navigator's look codes (its keys I K J L U O).
pub fn turn_code(dir: &str) -> Option<i64> {
    Some(match dir {
        "up" => 7,
        "down" => 8,
        "left" => 9,
        "right" => 10,
        "roll_left" => 11,
        "roll_right" => 12,
        _ => return None,
    })
}

/// The oldest request file of the folder (stale ones removed).
pub fn next_request(dir: &Path) -> Option<(String, Value)> {
    let mut reqs: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "req"))
        .filter_map(|p| Some((std::fs::metadata(&p).ok()?.modified().ok()?, p)))
        .collect();
    reqs.sort();
    for (t, p) in reqs {
        let text = std::fs::read_to_string(&p).ok();
        let _ = std::fs::remove_file(&p);
        if SystemTime::now().duration_since(t).unwrap_or_default() > STALE {
            continue;
        }
        let id = p.file_stem()?.to_string_lossy().into_owned();
        if let Some(v) = text.and_then(|t| json::parse(&t).ok()) {
            return Some((id, v));
        }
    }
    None
}

/// Writes the answer (and the picture) for request `id`.
pub fn answer(id: &str, r: Result<String, String>, pic: Option<(Vec<u8>, usize, usize)>) {
    let dir = folder();
    let mut fields: Vec<(String, Value)> = Vec::new();
    match r {
        Ok(t) => {
            fields.push(("ok".into(), Value::Bool(true)));
            fields.push(("text".into(), s(t)));
        }
        Err(e) => {
            crate::log::warn("mcp", &format!("window request: {e}"));
            fields.push(("ok".into(), Value::Bool(false)));
            fields.push(("text".into(), s(e)));
        }
    }
    if let Some((rgb, w, h)) = pic.filter(|(rgb, w, h)| *w > 0 && *h > 0 && rgb.len() >= w * h * 3) {
        // (at most 640 pixels as JPEG: enough to judge the view, light in
        // the assistant's context)
        let (rgb, w, h) = crate::history::downscale(&rgb, w, h, 640, 640);
        let png = dir.join(format!("{id}.jpg"));
        if std::fs::write(&png, crate::jpeg::encode(w, h, &rgb, 85)).is_ok() {
            fields.push(("picture".into(), s(png.display().to_string())));
        }
    }
    let tmp = dir.join(format!("{id}.tmp"));
    if std::fs::write(&tmp, Value::Obj(fields).to_json()).is_ok() {
        let _ = std::fs::rename(&tmp, dir.join(format!("{id}.res")));
    }
}

/// The MCP side: sends `action` to the open window and waits for its
/// answer: the text and the picture (PNG bytes).
pub fn request(action: &Action) -> Result<(String, Option<Vec<u8>>), String> {
    let dir = folder();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let id = format!("{}-{}", std::process::id(), SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_nanos());
    let (tmp, req, res) = (dir.join(format!("{id}.tmp")), dir.join(format!("{id}.req")), dir.join(format!("{id}.res")));
    std::fs::write(&tmp, action.to_json().to_json()).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &req).map_err(|e| format!("{}: {e}", req.display()))?;
    let t0 = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(100));
        if res.exists() {
            break;
        }
        // not taken within a few seconds: no window is open, unless its
        // state file says it is (then it is busy: waited for longer)
        if req.exists() && t0.elapsed() > Duration::from_secs(4) {
            let open = WindowState::read(&dir).is_some_and(|st| st.alive());
            if !open || t0.elapsed() > BUSY_WAIT {
                // (taken in this very moment: the answer comes, waited for)
                if std::fs::remove_file(&req).is_ok() {
                    return Err(if open { "the Mandelbulb3D window is open but does not answer (a dialog open in it, or it is busy): try again in a moment".into() } else { NOT_OPEN.into() });
                }
            }
        }
        if t0.elapsed() > PICTURE_WAIT + Duration::from_secs(15) {
            return Err("the window did not answer in time".into());
        }
    }
    let text = std::fs::read_to_string(&res).map_err(|e| format!("{}: {e}", res.display()))?;
    let _ = std::fs::remove_file(&res);
    let v = json::parse(&text)?;
    let msg = v.get("text").and_then(Value::as_str).unwrap_or("").to_string();
    let pic = v.get("picture").and_then(Value::as_str).map(PathBuf::from).and_then(|p| {
        let d = std::fs::read(&p).ok();
        let _ = std::fs::remove_file(&p);
        d
    });
    if v.get("ok").and_then(Value::as_bool) == Some(true) {
        Ok((msg, pic))
    } else {
        Err(msg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_parse_and_round_trip() {
        let p = |t: &str| Action::parse(&json::parse(t).unwrap());
        assert_eq!(p(r#"{"action":"move","direction":"Forward","steps":3}"#).unwrap(), Action::Move { dir: "forward".into(), steps: 3, fine: false });
        assert_eq!(p(r#"{"action":"turn","direction":"roll left","degrees":15}"#).unwrap(), Action::Turn { dir: "roll_left".into(), degrees: Some(15.0) });
        assert_eq!(p(r#"{"action":"view_to_main"}"#).unwrap(), Action::ToMain);
        assert_eq!(p(r#"{"action":"scene"}"#).unwrap(), Action::Scene);
        assert_eq!(Action::parse(&Action::Scene.to_json()).unwrap(), Action::Scene);
        let ap = Action::Apply { changes: "de_stop = 2\nraystep = 0.3".into(), calculate: true };
        assert_eq!(Action::parse(&ap.to_json()).unwrap(), ap);
        let live = Action::Apply { changes: "depth_fog = 20".into(), calculate: false };
        assert_eq!(Action::parse(&live.to_json()).unwrap(), live);
        assert_eq!(p(r#"{"action":"apply","changes":"zoom = 2"}"#).unwrap(), Action::Apply { changes: "zoom = 2".into(), calculate: true });
        assert_eq!(p(r#"{"action":"state"}"#).unwrap(), Action::State);
        assert!(p(r#"{"action":"apply"}"#).is_err());
        assert!(p(r#"{"action":"apply","changes":"background_image = /etc/passwd"}"#).is_err());
        assert!(p(r#"{"action":"move","direction":"sideways"}"#).is_err());
        assert!(p(r#"{"action":"delete"}"#).is_err());
        // load: parameter files that are there, nothing else
        let m3p = std::env::temp_dir().join(format!("mb3d-remote-load-{}.m3p", std::process::id()));
        std::fs::write(&m3p, "x").unwrap();
        let req = obj([("action", s("load")), ("file", s(m3p.display().to_string()))]);
        assert_eq!(Action::parse(&req).unwrap(), Action::Load { file: m3p.clone() });
        assert!(p(r#"{"action":"load","file":"/nonexistent/x.m3p"}"#).is_err());
        let exe = m3p.with_extension("m3a");
        std::fs::write(&exe, "x").unwrap();
        assert!(Action::parse(&obj([("action", s("load")), ("file", s(exe.display().to_string()))])).is_err());
        let _ = std::fs::remove_file(&m3p);
        let _ = std::fs::remove_file(&exe);
        assert!(p(r#"{}"#).is_err());
        for a in [
            Action::Open,
            Action::Reset,
            Action::Look,
            Action::ToMain,
            Action::Calculate,
            Action::Move { dir: "up".into(), steps: 2, fine: true },
            Action::Turn { dir: "left".into(), degrees: Some(30.0) },
            Action::Turn { dir: "down".into(), degrees: None },
        ] {
            assert_eq!(Action::parse(&json::parse(&a.to_json().to_json()).unwrap()).unwrap(), a);
        }
        // the steps stay within reason
        assert_eq!(p(r#"{"action":"move","direction":"back","steps":1000}"#).unwrap(), Action::Move { dir: "back".into(), steps: 50, fine: false });
    }

    #[test]
    fn stale_and_broken_requests_are_dropped() {
        let dir = std::env::temp_dir().join(format!("mb3d-remote-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.req"), "not json").unwrap();
        std::fs::write(dir.join("b.req"), r#"{"action":"look"}"#).unwrap();
        std::fs::write(dir.join("c.txt"), r#"{"action":"look"}"#).unwrap();
        let (id, v) = next_request(&dir).unwrap();
        assert_eq!(id, "b");
        assert_eq!(v.get("action").and_then(Value::as_str), Some("look"));
        assert!(next_request(&dir).is_none());
        assert!(dir.join("c.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_windows_state_is_written_and_read() {
        let dir = std::env::temp_dir().join(format!("mb3d-remote-state-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(WindowState::read(&dir).is_none());
        let st = WindowState::new("00ff".into(), true, true);
        st.publish(&dir);
        let back = WindowState::read(&dir).unwrap();
        assert_eq!(back, st);
        assert!(back.alive());
        assert!(!dir.join("state.tmp").exists());
        // an old one: the window is gone
        let old = WindowState { time: st.time - 60, ..st };
        old.publish(&dir);
        assert!(!WindowState::read(&dir).unwrap().alive());
        // fresh leftovers stay
        std::fs::write(dir.join("1.res"), "{}").unwrap();
        sweep(&dir);
        assert!(dir.join("1.res").exists() && dir.join("state.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
