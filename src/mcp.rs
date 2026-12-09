//! `mb3d mcp`: the program's tools for AI assistants (Model Context
//! Protocol): an assistant on this computer (Claude's desktop app, Claude
//! Code, ...) starts `mb3d mcp` and sends it JSON-RPC requests, a line each,
//! on the standard input; the answers go to the standard output.  No network:
//! the assistant's app starts the program, nothing listens anywhere.
//!
//! The tools read parameter files and write only into one folder (`AI` in
//! the data folder, or `--output`); they never delete anything.  A picture
//! larger than `--max-pixels` (4K) is calculated only after the user agreed
//! (`confirm_large`), and a calculation stops after `--max-minutes` (10).
//! Every call goes to the log (kind `mcp`).

use crate::json::{self, obj, s, Value};
use crate::scene::Scene;
use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The protocol versions this side speaks (the newest first).
#[path = "mcp_more.rs"]
mod more;

const PROTOCOLS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
/// The previews returned to the assistant: at most this wide or high.
const THUMB: usize = 512;
/// The page an app that knows MCP Apps (Claude's desktop app, claude.ai)
/// shows in the chat under render, variations and preview_folder: it shows
/// the call's pictures to the user too.  Without it the picture reaches
/// only the assistant (issue 39: "Where is the picture? I cannot see it!").
const VIEW_URI: &str = "ui://mb3d/picture.html";
const VIEW_MIME: &str = "text/html;profile=mcp-app";
const VIEW_HTML: &str = include_str!("mcp_view.html");

pub struct Options {
    pub output: PathBuf,
    pub max_pixels: u64,
    pub max_secs: u64,
}

impl Default for Options {
    fn default() -> Options {
        Options { output: crate::appdirs::work_folder("AI"), max_pixels: 3840 * 2160, max_secs: 600 }
    }
}

const INSTRUCTIONS: &str = "mb3d renders 3D fractals (Mandelbulb3D). Work with parameter files \
(.m3p, .m3i, text parameters): describe_scene shows a file's settings as `key = value` lines; \
change_scene writes a copy with changes; render calculates a picture (preview: true for a quick \
small one) and shows it to you, so you can judge it and adjust. Read scene_guide once before \
changing settings: it says which keys do what (light colours, brightness, fog, detail, camera) \
and how to change lights and formulas. recent_pictures lists what the user calculated or opened \
lately in the desktop program, recent_log what happened there; window is the Mandelbulb3D \
window the user has open: its status, changes put into it and calculated there for the user to \
see (action apply; the window's undo goes back), its Navigator flown (for spoken wishes like \
'fly closer, look left'); \
file: \"window\" in describe_scene, change_scene, render and variations is the scene open in the \
program now, with the user's changes there not calculated yet: use it when the user speaks of \
the picture they have open or settings they just changed in the program; \
recent_log with kind \"scene\" tells what the user changed in the window, whether it is \
calculated yet, and what was calculated when (in the keys of the scene text); \
preview_folder shows the files \
of a folder; formula_help lists formulas and their settings. Pictures and files are written \
only into the output folder named in the answers. Renders above the size limit need the user's \
agreement: ask, then pass confirm_large: true (some apps ask the user themselves). render with montecarlo: true path traces (softer, \
more natural light; slower). save puts a picture or scene where the user says (png, jpg, m3p): use it for mb3d's files \
rather than other file tools, it writes on the user's computer directly (the Desktop is \
%USERPROFILE%\\Desktop on Windows, ~/Desktop elsewhere). \
animate makes a GIF or AVI: a flight to another scene (make it with change_scene), a turntable \
(orbit: true) or keyframes (keyframes: the next keyframes as changes; saved as an .m3a project too). \
custom_formula writes a new formula (Pascal, as Mandelbulb3D's JIT formulas) and tests it; \
import_map makes a picture a numbered map (height maps, surface colour, light maps); export_3d \
exports the object as a mesh (OBJ, PLY, STL), voxel slices or a depth map; batch renders many \
files with the same changes.";

/// What the keys of a scene do, for an assistant turning wishes into
/// settings (the `scene_guide` tool).
pub(crate) const GUIDE: &str = "\
How to change a scene (mb3d scene text, as describe_scene shows it)

`changes` (change_scene, and the window tool's apply) are `key = value` lines; everything not
named stays as it is:
- GLOBAL keys (the lines before the first [formula] or [light] section) as they are. Write
  them FIRST: every line after a section header belongs to that light or formula.
- One light: a `[light N]` section (N = 1..6, the light's slot) and under it only the keys to
  change, e.g.
    [light 2]
    color = #FFB868
    amplitude = 1.4
  `on = true` / `on = false` switches the light on or off; a light that was off comes on with
  the keys given. The other lights stay.
- One formula: a `[formula N]` section (N = its place in the hybrid, from 1) with the keys to
  change (name, iterations, its own values). `[formula N]` with N one past the last adds a
  formula there (give its name); the global line `remove_formula = N` takes one out.
- Do NOT write a bare `[light]` or `[formula]` (without a number) in `changes`: a bare [light]
  starts the list of lights anew (all others go off), a bare [formula] adds a formula.
change_scene also takes `scene`: the WHOLE scene text from describe_scene with your edits, for
rebuilding everything at once; seldom needed.

Lights ([light N]; describe_scene shows them as [light] sections with `slot`)
- color = #RRGGBB: warmer = toward orange (#FFB868), cooler = toward blue (#A8C8FF).
- amplitude: the light's strength (brighter / darker).
- x_angle, y_angle: the direction the light comes from, in degrees.
- spec_power: highlight size (high = small sharp highlights); diffuse_func 0..3: shading style.
Overall light and colour (global keys)
- diffuse, specular, ambient: amounts of shaded light, highlights and ambient light (slider units,
  50 is about 1.0). ambient_top / ambient_bottom = #RRGGBB: colour of the ambient light from above
  and below. ambient_shadow: strength of ambient occlusion shading.
- gamma: overall brightness curve. roughness: surface roughness.
- color_start, color_end: the range of the colour palette over the surface; changing them
  shifts the colours. color_cycling, color_mul: how fast colours repeat.
Fog and background
- depth_fog: fog with distance (0 = none); depth_color, depth_color2 = #RRGGBB: fog / background
  colours; far_fog = true/false. dyn_fog: glowing fog in the object's gaps (53 = off);
  dynfog_color, dynfog_color2.
Camera
- zoom: larger = closer. fov: field of view in degrees (wider = more perspective).
- mid = x, y, z: the point looked at. rotation = x, y, z degrees (MB3D's view angles) turns the
  view; vgrads is the exact view matrix: do not edit it by hand, use rotation instead.
- width / height: picture size; better set through render (it keeps the look when scaling).
Detail and quality (each makes rendering slower)
- iterations: more = finer fractal detail. de_stop: smaller = more surface detail (0.5..2 usual).
- raystep: smaller = fewer gaps/errors (0.2..1). bin_search: surface accuracy steps.
- smooth_normals: 0..8, smoother shading.
Effects (calculated after the picture)
- shadows = off | all | 1,3 (hard shadows of lights); shadow_soft = true for soft ones.
- ao = off | ssao24 | ssao15 | deao: ambient occlusion type.
- dof = off | sorted (depth of field); dof_focus (fraction of the width), dof_aperture.
- mc_reflections = true/false, mc_reflection_amount 0..1: reflections.
Ground plane / water (not in MB3D; global keys)
- ground = y, 1.2 (axis x/y/z, position on it) or off: a plane calculated with the fractal, with
  shadows, occlusion and reflections; its solid side is the one away from the camera. +y points
  DOWN the screen in most views: try both signs and preview.
- ground_color = #RRGGBB; ground_reflect 0..1 (a mirror when mc_reflections is on);
  ground_waves = height, length (fractal units, e.g. 0.03, 0.4; height 0 = flat): water.
- Transparent water (shows with mc_reflections on, and in Monte Carlo): ground_transparency 0..1
  (0 = opaque); ground_absorption = how murky the water is, per fractal unit (0 = perfectly
  clear, 1 = one sees about a fractal unit deep, 3 = murky); ground_water_color = #RRGGBB the deep water's colour (a
  blue-green like #0A3C46 turns what is under water turquoise, red fading first);
  ground_ior = refraction index (1.33). Put the plane through the fractal for a half-submerged look.
  ground_scattering 0..1 (0 = none): the water glows towards the sun, wave crests shine through,
  light shafts and the fractal's shadows fall into it, what is under it glows (0.5 natural, 1
  strong; clearer water, e.g. ground_absorption 0.3, shows the shafts deeper); ground_scatter_dir
  0..0.95 (0.8: mostly forward, brightest looking towards the light).
Clouds (not in MB3D; painted over the picture, cheap to change)
- clouds = y, -1.2, -2.2 (axis, the layer's two heights) or off; cloud_density (1 = thick),
  cloud_coverage 0..1, cloud_size (features, fractal units), cloud_color = #RRGGBB,
  cloud_offset = x, y, z (moves the pattern; animate it for drifting clouds). They shade
  what lies under them. -y is up in most
  views: place the layer above the fractal and preview.
Surface material (not in MB3D; on top of the palette)
- material_fresnel 0..1 (edges reflect more; with mc_reflections), material_iridescence =
  amount, shift (0..1 each: a thin film's rainbow sheen), material_glow (0..: self-lit).
- material_emission = ten numbers, one per palette colour (0..: where the surface has that
  colour it shines in it; strong values like 20 to 60 make lamps), material_light_rays
  (0 = the parts only shine; 8 to 16: they also light what is around them, about a second).
- material_subsurface = ten numbers, one per palette colour (0..1: light goes into the
  surface, comes out softened and tinted, thin parts glow lit from behind: wax, jade),
  material_subsurface_depth (part of the picture's width, default 0.03; more: thicker
  parts let light through). Best with a lamp behind or beside the fractal.
Finishing (not in MB3D; a last pass over the picture, cheap to change)
- finish_exposure (stops), finish_tonemap = filmic | off (bright light rolls off softly),
  glow = strength, radius, threshold (e.g. 0.6, 0.02, 0.8: glow around bright light),
  finish_contrast -1..1, finish_saturation (1 = as is), finish_warmth -1..1 (orange / blue),
  vignette 0..1 (darker corners), chromatic 0..1 (a lens's colour fringes).
Droste effect (not in MB3D; the picture repeated in itself, after the finishing)
- droste = 0.5, 0.5, 0.12, 0.45 (centre x, y as parts of the width and height; inner and outer
  radius as parts of the shorter side: the ring kept) or off; droste_twist (1 Escher's spiral,
  0 concentric copies), droste_phase (0..1 zooms through one step; animate it for an endless
  zoom), droste_blend 0..1 (crossfade of neighbouring copies). Best with an object in the middle.
Surface detail (not in MB3D): detail = rough | stone | grain, strength, size, fineness
  (e.g. stone, 1.5, 0.05, 0.5; size in fractal units, about 1/20 of what the view shows) or off;
  detail_color 0..1: the colour varies with it.
Experimental speed-ups (not in MB3D, change the picture a little, off by default):
  experimental = on enables them, then step_relax = 1.3 (longer march steps, ~5 % faster,
  thin shells can show holes), secant_search = on, free_steps = on (no step limit without
  dynamic fog), occlusion_half = on (DE occlusion at half resolution, that stage up to 4x faster),
  cone_march = on (a coarse ray per block of pixels starts every pixel's march, the march up to
  60 % faster in open scenes, about a fifth on average on the processor).
DE combination (MB3D's DEcombinate; `alternate` hybrids when the key is missing): the formula
  slots form two parts whose distances are combined. de_combination = min (union), max
  (intersection), max_inverted (part 1 minus part 2), smooth_linear / smooth (rounded union,
  decomb_smooth = radius), mix (part 1 iterates first, then part 2, which must be dIFS (such
  as HeightMapIFS), shapes the point it left: the surface of part 2 bent by part 1; decomb_mix_pow
  scales its distance, decomb_mix_color 0 both / 1 part 1 / 2 part 2 colours). Slots, counted
  from 1: decomb_end1 = last slot of part 1; decomb_start2, decomb_end2 = part 2;
  decomb_repeat2 = slot part 2 repeats from; decomb_iterations2 = part 2's max iterations.
  Keep the slots when changing formulas: moving a formula to another slot changes the parts.
Two objects (not in MB3D): with de_combination, the second part placed apart:
  part2_position = x, y, z; part2_rotation = degrees x, y, z; part2_scale (1 = as is).
HDR lighting: background_image = a .hdr picture (with background_direct = false) lights a
  montecarlo render; its sun becomes a light with soft shadows.
Formulas ([formula N], up to 6, an alternating hybrid)
- name, iterations, and the formula's own values (formula_help NAME lists them). Small changes
  of a formula value can change the shape a lot; preview after each.
The open program: file: `window` is its scene (also what the user has not calculated yet);
  the window tool's apply puts changes into it (the same lines as above) and calculates them
  there; recent_log with kind scene tells what the user changed there.

Work in small steps: change, preview, look, adjust.";

/// What the reader thread and the running tool share.
struct Session {
    /// the client asks the user for us (`elicitation`)
    elicits: bool,
    /// the running call's id (as JSON) and its progress token
    current: Option<String>,
    progress: Option<Value>,
    /// calls the client cancelled before they started
    cancelled: Vec<String>,
    /// the client's answers to our own requests (id, answer)
    answers: Vec<(String, Value)>,
    asked: u64,
}

static SESSION: Mutex<Session> =
    Mutex::new(Session { elicits: false, current: None, progress: None, cancelled: Vec::new(), answers: Vec::new(), asked: 0 });
/// The client cancelled the running call.
static STOP: AtomicBool = AtomicBool::new(false);
/// The running call reports its progress; when it last did (ms since the start).
static PROGRESS: AtomicBool = AtomicBool::new(false);
static PROGRESS_AT: AtomicU64 = AtomicU64::new(0);

fn session() -> std::sync::MutexGuard<'static, Session> {
    SESSION.lock().unwrap_or_else(|e| e.into_inner())
}

/// The user stopped the running call in the assistant's app
/// (`notifications/cancelled`): the tools' calculations end as at their
/// time limit.
pub(crate) fn cancelled() -> bool {
    STOP.load(Ordering::Relaxed)
}

fn send_line(v: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{}", v.to_json());
    let _ = out.flush();
}

/// How far the running call is, for apps that show it (at most once a
/// second; only when the call came with a progress token).
pub(crate) fn progress(done: usize, total: usize, what: &str) {
    if !PROGRESS.load(Ordering::Relaxed) {
        return;
    }
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let now = START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1000;
    let last = PROGRESS_AT.load(Ordering::Relaxed);
    if now < last + 1000 || PROGRESS_AT.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_err() {
        return;
    }
    let Some(token) = session().progress.clone() else { return };
    send_line(&obj([
        ("jsonrpc", s("2.0")),
        ("method", s("notifications/progress")),
        ("params", obj([("progressToken", token), ("progress", Value::Num(done as f64)), ("total", Value::Num(total.max(1) as f64)), ("message", s(what))])),
    ]));
}

/// The user asked in the assistant's app itself (MCP elicitation), where
/// it can: Some(agreed), or None when the app cannot ask (then the
/// assistant asks in the chat, as before).
pub(crate) fn ask_user(message: &str) -> Option<bool> {
    let id = {
        let mut se = session();
        if !se.elicits {
            return None;
        }
        se.asked += 1;
        format!("mb3d-ask-{}", se.asked)
    };
    send_line(&obj([
        ("jsonrpc", s("2.0")),
        ("id", s(id.as_str())),
        ("method", s("elicitation/create")),
        ("params", obj([("message", s(message)), ("requestedSchema", obj([("type", s("object")), ("properties", Value::Obj(Vec::new()))]))])),
    ]));
    crate::log::info("mcp", &format!("asked the user: {message}"));
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(600) && !cancelled() {
        let got = {
            let mut se = session();
            se.answers.iter().position(|(i, _)| *i == id).map(|i| se.answers.remove(i).1)
        };
        if let Some(v) = got {
            // (an app that says it asks and then cannot: as if it could not)
            let action = v.get("result").and_then(|r| r.get("action")).and_then(Value::as_str)?;
            crate::log::info("mcp", &format!("the user's answer: {action}"));
            return Some(action == "accept");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Some(false)
}

/// The user's agreement to something large: `confirm_large` of the call,
/// or the user asked directly. Ok(false): not agreed yet, the assistant
/// is to ask (the caller's own message says so).
pub(crate) fn agreed(a: &Value, what: &str) -> Result<bool, String> {
    if a.get("confirm_large").and_then(Value::as_bool).unwrap_or(false) {
        return Ok(true);
    }
    match ask_user(&format!("{what} Go on?")) {
        Some(true) => Ok(true),
        Some(false) => Err(format!("the user said no ({what})")),
        None => Ok(false),
    }
}

/// A line of the input the reader thread deals with itself, while a tool
/// runs: a call cancelled, an answer to a question of ours.
fn routed(v: &Value) -> bool {
    match v.get("method").and_then(Value::as_str) {
        Some("notifications/cancelled") => {
            if let Some(id) = v.get("params").and_then(|p| p.get("requestId")).map(Value::to_json) {
                let mut se = session();
                if se.current.as_deref() == Some(id.as_str()) {
                    STOP.store(true, Ordering::Relaxed);
                } else {
                    se.cancelled.push(id);
                }
            }
            true
        }
        None if v.get("id").is_some() && (v.get("result").is_some() || v.get("error").is_some()) => {
            if let Some(id) = v.get("id").and_then(Value::as_str) {
                session().answers.push((id.to_string(), v.clone()));
            }
            true
        }
        _ => false,
    }
}

/// Serves requests until the input ends.
pub fn serve(opt: Options) -> Result<(), String> {
    crate::log::info("mcp", &format!("MCP mode started; output folder {}", opt.output.display()));
    // the formulas written with custom_formula
    let own = opt.output.join("Formulas");
    if own.is_dir() {
        crate::formulas::add_formula_dir_once(&own);
    }
    // the input is read beside the work, so that a running call can be
    // cancelled and the user's answers reach it
    let (tx, rx) = std::sync::mpsc::channel::<Result<Value, String>>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if line.trim().is_empty() {
                continue;
            }
            let v = json::parse(&line);
            if v.as_ref().is_ok_and(routed) {
                continue;
            }
            if tx.send(v).is_err() {
                break;
            }
        }
    });
    for req in rx {
        let reply = match req {
            Ok(req) => handle(&opt, &req),
            Err(e) => Some(error_reply(Value::Null, -32700, &format!("parse error: {e}"))),
        };
        if let Some(r) = reply {
            send_line(&r);
        }
    }
    crate::log::info("mcp", "MCP mode ended (the assistant closed it)");
    Ok(())
}

fn error_reply(id: Value, code: i32, msg: &str) -> Value {
    obj([("jsonrpc", s("2.0")), ("id", id), ("error", obj([("code", Value::Num(code as f64)), ("message", s(msg))]))])
}

fn result_reply(id: Value, result: Value) -> Value {
    obj([("jsonrpc", s("2.0")), ("id", id), ("result", result)])
}

/// The answer to a request (None for a notification).
fn handle(opt: &Options, req: &Value) -> Option<Value> {
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let id = req.get("id").cloned();
    let params = req.get("params").cloned().unwrap_or(Value::Obj(Vec::new()));
    let Some(id) = id else {
        return None; // a notification (initialized, cancelled, ...)
    };
    Some(match method {
        "initialize" => {
            session().elicits = params.get("capabilities").and_then(|c| c.get("elicitation")).is_some();
            crate::log::info(
                "mcp",
                &format!(
                    "the assistant's app: {}; it can: {}",
                    params.get("clientInfo").map(Value::to_json).unwrap_or_default(),
                    params.get("capabilities").map(Value::to_json).unwrap_or_default()
                ),
            );
            let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOLS[0]);
            let version = if PROTOCOLS.contains(&asked) { asked } else { PROTOCOLS[0] };
            result_reply(
                id,
                obj([
                    ("protocolVersion", s(version)),
                    ("capabilities", obj([("tools", obj([("listChanged", Value::Bool(false))])), ("resources", Value::Obj(Vec::new()))])),
                    ("serverInfo", obj([("name", s("mb3d")), ("title", s("Mandelbulb3D (mb3d-rs)")), ("version", s(env!("CARGO_PKG_VERSION")))])),
                    ("instructions", s(INSTRUCTIONS)),
                ]),
            )
        }
        "ping" => result_reply(id, Value::Obj(Vec::new())),
        "tools/list" => result_reply(id, obj([("tools", tools())])),
        "resources/list" => result_reply(
            id,
            obj([("resources", Value::Arr(vec![obj([("uri", s(VIEW_URI)), ("name", s("mb3d picture")), ("description", s("Shows the pictures of render, variations and preview_folder in the chat")), ("mimeType", s(VIEW_MIME))])]))]),
        ),
        "resources/read" => match params.get("uri").and_then(Value::as_str) {
            Some(VIEW_URI) => result_reply(
                id,
                obj([("contents", Value::Arr(vec![obj([("uri", s(VIEW_URI)), ("mimeType", s(VIEW_MIME)), ("text", s(VIEW_HTML)), ("_meta", obj([("ui", obj([("prefersBorder", Value::Bool(false))]))]))])]))]),
            ),
            other => error_reply(id, -32002, &format!("no resource {}", other.unwrap_or(""))),
        },
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            let args = params.get("arguments").cloned().unwrap_or(Value::Obj(Vec::new()));
            // (the panel's looks, every second, stay out of the log)
            let quiet = matches!(name.as_str(), "window_state" | "thumbnail");
            if !quiet {
                crate::log::info("mcp", &format!("tool {name} {}", args.to_json()));
            }
            let key = id.to_json();
            {
                let mut se = session();
                if let Some(i) = se.cancelled.iter().position(|c| *c == key) {
                    se.cancelled.remove(i);
                    crate::log::info("mcp", &format!("tool {name}: cancelled before it started"));
                    return None;
                }
                se.current = Some(key);
                se.progress = params.get("_meta").and_then(|m| m.get("progressToken")).cloned();
                PROGRESS.store(se.progress.is_some(), Ordering::Relaxed);
                STOP.store(false, Ordering::Relaxed);
            }
            let t0 = Instant::now();
            let r = window_file(&args).and_then(|(args, note)| {
                let (mut c, m) = call_with_meta(opt, &name, &args)?;
                if let Some(n) = note {
                    c.insert(0, text(&n));
                }
                Ok((c, m))
            });
            let secs = t0.elapsed().as_secs_f64();
            let stopped = {
                let mut se = session();
                se.current = None;
                se.progress = None;
                PROGRESS.store(false, Ordering::Relaxed);
                STOP.swap(false, Ordering::Relaxed)
            };
            if stopped {
                // (a cancelled call gets no answer)
                crate::log::info("mcp", &format!("tool {name} stopped by the user after {secs:.1} s"));
                return None;
            }
            let (content, meta, is_error) = match r {
                Ok((c, m)) => {
                    if !quiet {
                        crate::log::info("mcp", &format!("tool {name} done in {secs:.1} s"));
                    }
                    (c, m, false)
                }
                Err(e) => {
                    if !quiet {
                        crate::log::warn("mcp", &format!("tool {name}: {e}"));
                    }
                    (vec![text(&e)], None, true)
                }
            };
            let mut res = vec![("content".to_string(), Value::Arr(content)), ("isError".to_string(), Value::Bool(is_error))];
            if let Some(m) = meta {
                res.push(("_meta".to_string(), m));
            }
            result_reply(id, Value::Obj(res))
        }
        _ => error_reply(id, -32601, &format!("unknown method {method}")),
    })
}

fn text(t: &str) -> Value {
    obj([("type", s("text")), ("text", s(t))])
}

fn image(rgb: &[u8], w: usize, h: usize) -> Value {
    let (t, tw, th) = crate::history::downscale(rgb, w, h, THUMB, THUMB);
    obj([("type", s("image")), ("data", s(json::base64(&crate::png::encode_rgb(tw, th, &t)))), ("mimeType", s("image/png"))])
}

/// A property of a tool's input: (name, JSON type, description).
fn schema(props: &[(&str, &str, &str)], required: &[&str]) -> Value {
    Value::Obj(vec![
        ("type".into(), s("object")),
        ("properties".into(), Value::Obj(props.iter().map(|(n, t, d)| (n.to_string(), obj([("type", s(*t)), ("description", s(*d))]))).collect())),
        ("required".into(), Value::Arr(required.iter().map(|r| s(*r)).collect())),
    ])
}

fn tool(name: &str, title: &str, description: &str, input: Value) -> Value {
    obj([("name", s(name)), ("title", s(title)), ("description", s(description)), ("inputSchema", input)])
}

/// A tool whose answer holds pictures: the app shows them with the view
/// (`_meta.ui.resourceUri`; the flat key for apps of early 2026).
fn with_view(t: Value) -> Value {
    let Value::Obj(mut fields) = t else { return t };
    fields.push(("_meta".into(), obj([("ui", obj([("resourceUri", s(VIEW_URI))])), ("ui/resourceUri", s(VIEW_URI))])));
    Value::Obj(fields)
}

fn tools() -> Value {
    Value::Arr(vec![
        tool(
            "describe_scene",
            "Describe a parameter file",
            "The settings of a Mandelbulb3D parameter file (.m3p, .m3i or text parameters) as `key = value` lines: size, camera, formulas and their values, lights, colours, quality. Use the same keys with change_scene.",
            schema(&[("file", "string", "the parameter file (a full path), or `window`: what is open in the program's window now, also changes not calculated yet")], &["file"]),
        ),
        tool(
            "change_scene",
            "Change settings and save a copy",
            "Writes a copy of a parameter file with changes (the file itself stays as it is): `changes` are `key = value` lines: global keys, and [light N] / [formula N] sections that change one light or formula in place (see scene_guide); or `scene` is the whole scene text from describe_scene, edited. The copy goes into the output folder; its path and the changed lines are in the answer. To change what is open in the program's window itself, use the window tool (action apply).",
            schema(
                &[
                    ("file", "string", "the parameter file to start from, or `window`: what is open in the program's window now, also changes not calculated yet"),
                    ("changes", "string", "`key = value` lines; [light N] / [formula N] sections for one light or formula"),
                    ("scene", "string", "the whole edited scene text (instead of changes)"),
                    ("name", "string", "a name for the copy (without extension); optional"),
                ],
                &["file"],
            ),
        ),
        with_view(tool(
            "render",
            "Render a picture",
            "Calculates the picture of a parameter file (with its shadows, ambient occlusion and other effects) and saves it as PNG in the output folder; the answer shows it (at most 512 pixels). `preview: true` renders a quick small one (640 wide) to judge a change. Without width/height the file's own size is used. Above the size limit (4K by default) ask the user first and pass `confirm_large: true`. `montecarlo: true` path traces it instead (MB3D's Monte Carlo renderer: soft light from the sky and lights, bounced light, soft shadows, reflections and transparency as the mc_ keys say); much slower, refined until `rays` per pixel (default 64, preview 16).",
            schema(
                &[
                    ("file", "string", "the parameter file, or `window`: what is open in the program's window now, also changes not calculated yet"),
                    ("preview", "boolean", "a quick small picture"),
                    ("width", "number", "picture width in pixels (keeps the proportions unless height is given too)"),
                    ("height", "number", "picture height in pixels"),
                    ("name", "string", "a name for the PNG (without extension); optional"),
                    ("confirm_large", "boolean", "the user agreed to a picture above the size limit"),
                    ("montecarlo", "boolean", "path traced (Monte Carlo) instead of the normal calculation"),
                    ("rays", "number", "montecarlo: rays per pixel on average to stop at (more = less noise, slower; default 64, preview 16)"),
                    ("denoise", "boolean", "montecarlo: filter the remaining noise (default true)"),
                ],
                &["file"],
            ),
        )),
        tool(
            "save",
            "Save a picture or scene where the user says",
            "Use this to save mb3d's pictures and scenes where the user wants them (Desktop, Pictures, any folder): it runs on the user's computer, beside mb3d, and needs no folder access or upload, so prefer it to other file tools for these files. Copies a picture (PNG or JPG) or a scene (parameter file, or `window`: the open program's scene) to the place the user named: a folder, or a full file name. The extension (or `format`) says what is written: png, jpg (a PNG is converted) or m3p (a scene, MB3D's parameter file). An existing file is not replaced: ask the user, then pass overwrite: true. The folder must exist.",
            schema(
                &[
                    ("file", "string", "what to save: a picture or parameter file (e.g. one the other tools made), or `window`"),
                    ("to", "string", "a folder, or a full file name (a full path)"),
                    ("format", "string", "png, jpg or m3p; optional (default: the extension of `to`, else the file's own kind)"),
                    ("overwrite", "boolean", "the user agreed to replace an existing file"),
                ],
                &["file", "to"],
            ),
        ),
        tool(
            "animate",
            "Make an animation",
            "Renders an animation as a video: a camera flight from `file` to the scene `to` (everything that differs is blended: camera, lights, colours, formula values; make `to` with change_scene, e.g. a closer zoom or a turned view), or with orbit: true a turntable around the object of `file`, or keyframes as in Mandelbulb3D's animation window: `file` is the first keyframe and `keyframes` the next ones, each {\"changes\": key = value lines put on the keyframe before (e.g. a zoom, a turn, other colours), or \"file\": a parameter file, and \"frames\": the frames from the keyframe before to \
             this one (default 24)}; the motion runs smoothly through them (interpolation: smooth, default, or linear; loop: true goes back to the first), and the project is saved as an .m3a file the program's Animation window opens, or `project`: an .m3a or .m3k file to render. The frames are saved as JPEG pictures in a folder of the output folder, and joined into an animated GIF (small, loops; default) or an AVI video (format: avi; plays in VLC, opens in video editors). The answer shows the frames at a quarter and at the middle. Large animations (many frames or big pictures) need the user's \
             agreement: ask, then pass confirm_large: true.",
            schema(
                &[
                    ("file", "string", "the scene to start from, or `window`"),
                    ("to", "string", "the scene to fly to (a parameter file); or use orbit"),
                    ("orbit", "boolean", "a whole turn around the object instead of a flight"),
                    ("axis", "string", "orbit: auto (default: the axis of the scene's ground or clouds, else the fractal's axis nearest the picture's up), view (the view's vertical axis, as the program's Turntable button), x, y or z. Look at both frames shown: if the object lies on its side or upside down in either, make it again with another axis"),
                    ("keyframes", "array", "the keyframes after `file`: objects with changes or file, and frames"),
                    ("interpolation", "string", "keyframes: smooth (default) or linear"),
                    ("loop", "boolean", "keyframes: back to the first keyframe at the end"),
                    ("project", "string", "an animation file (.m3a, .m3k) to render instead of file"),
                    ("frames", "number", "flight or turntable: number of frames (2 to 600, default 48)"),
                    ("fps", "number", "frames per second (1 to 60, default 24)"),
                    ("width", "number", "frame width in pixels (default 480; height keeps the proportions)"),
                    ("format", "string", "gif (default) or avi"),
                    ("name", "string", "a name for the folder and the video (without extension); optional"),
                    ("confirm_large", "boolean", "the user agreed to a large animation"),
                ],
                &[],
            ),
        ),
        with_view(tool(
            "variations",
            "Make random variations",
            "Breeds 15 random variations of a parameter file (Mandelbulb3D's MutaGen: other formulas, values, iterations) and shows them on one sheet. Each is saved as a parameter file in a folder in the output folder; render one of them to see it large.",
            schema(&[("file", "string", "the parameter file, or `window`: what is open in the program's window now, also changes not calculated yet"), ("seed", "number", "a number for repeatable variations; optional")], &["file"]),
        )),
        tool(
            "scene_guide",
            "How to change scene settings",
            "Which scene keys do what (light colours and strength, fog, background, camera, detail, effects, formulas) and how to change one light or formula in place. Read it once before changing settings.",
            schema(&[], &[]),
        ),
        tool(
            "formula_help",
            "Formulas and their settings",
            "Without a name: the names of all formulas (built-in and from the formula folder). With a name: that formula's settings and their default values.",
            schema(&[("name", "string", "a formula name; optional")], &[]),
        ),
        with_view(tool(
            "preview_folder",
            "Preview the files of a folder",
            "Small previews of the parameter files in a folder (up to 24, newest first) on one numbered sheet, with the list of files.",
            schema(&[("folder", "string", "the folder (a full path)"), ("count", "number", "how many (default 12, at most 24)")], &["folder"]),
        )),
        tool(
            "recent_pictures",
            "What the user worked on lately",
            "The pictures the user calculated in the desktop program lately (their parameter files, kept in its History), and the files opened and saved, newest first.",
            schema(&[("count", "number", "how many (default 10)")], &[]),
        ),
        tool(
            "recent_log",
            "What happened in the program lately",
            "The newest lines of the program's log: what the user did in its windows, calculations with their times, messages, warnings and errors.",
            schema(
                &[
                    ("lines", "number", "how many lines (default 40)"),
                    ("kind", "string", "only one kind: scene (what changed in the scene, calculated or not), ui, calc, message, file, window, console, session, mcp; optional"),
                ],
                &[],
            ),
        ),
        with_view(tool(
            "window",
            "The open Mandelbulb3D window",
            "Everything done in the Mandelbulb3D window the user has open, in one tool. action: status (is it open, is it calculating, what the user changed there and has not calculated yet); apply (changes: `key = value` lines as change_scene takes them, also [light N] / [formula N] sections, put into the window's fields and calculated there, so the user sees it in the program; its undo button goes back; calculate: false only fills the fields); calculate (the main window's Calculate 3D, its picture in the answer); load (file: a parameter file opened in the main window and calculated, e.g. \
             one you changed or rendered; the scene open before stays in the program's History). The Navigator (it opens with the main window's view when it is closed, and its picture comes back): open, look (the picture and position only), move (direction forward, back, left, right, up, down; steps, default 1, each a step of the Navigator's width that shrinks near the surface; fine: an eighth), turn (direction left, right, up, down, roll_left, roll_right; degrees, default the Navigator's angle), reset (the main window's view again), to_main (the Navigator's view into the main window). For \
             spoken wishes: 'fly closer' is move forward, 'look left' turn left. Change one thing at a time and look at the picture before the next step. To read the window's scene use file: `window` with describe_scene, render and the other tools.",
            schema(
                &[
                    ("action", "string", "status, apply, calculate, load, open, look, move, turn, reset or to_main"),
                    ("changes", "string", "apply: `key = value` lines (and [light N] / [formula N] sections)"),
                    ("calculate", "boolean", "apply: false puts the changes into the fields without calculating (default true)"),
                    ("file", "string", "load: the parameter file (.m3p, .m3i, .m3s; a full path)"),
                    ("direction", "string", "for move: forward, back, left, right, up, down; for turn: left, right, up, down, roll_left, roll_right"),
                    ("steps", "number", "move: how many steps (1 to 50, default 1)"),
                    ("fine", "boolean", "move: an eighth of a step"),
                    ("degrees", "number", "turn: the angle (default the Navigator's own)"),
                ],
                &["action"],
            ),
        )),
        app_only(tool(
            "adjust",
            "The picture panel's sliders",
            "Called by mb3d's picture panel, not by the assistant: the scene with the panel's values (finish_exposure, finish_warmth, depth_fog, zoom; fly_x, fly_y: a tapped point, fractions of the picture) as a copy in the output folder, and its quick picture. With file `window` the values go into the open program's fields at once (not calculated there), and the picture is of the window's scene.",
            schema(
                &[
                    ("file", "string", "the scene the panel shows"),
                    ("finish_exposure", "number", "exposure in stops"),
                    ("finish_warmth", "number", "-1 (blue) to 1 (orange)"),
                    ("depth_fog", "number", "fog with distance (0 = none)"),
                    ("zoom", "number", "larger = closer"),
                    ("fly_x", "number", "a tapped point: 0 (left) to 1 (right)"),
                    ("fly_y", "number", "a tapped point: 0 (top) to 1 (bottom)"),
                    ("width", "number", "the picture's width (160 to 1280, default 640)"),
                    ("changes", "string", "key = value lines of the panel's setting tabs; [light N] and [formula N] sections change that light or formula in place"),
                    ("scene", "string", "a whole scene text to go back to (the panel's undo)"),
                    ("undo_from", "string", "linked undo: the scene text after the panel's step"),
                    ("undo_to", "string", "linked undo: the scene text before it (only what differs goes back)"),
                ],
                &["file"],
            ),
        )),
        app_only(tool(
            "window_state",
            "Whether the program's scene changed",
            "Called by mb3d's picture panel, not by the assistant: the fingerprint of the scene in the open program's window (it changes with any setting).",
            schema(&[("panel", "string", "the text of the answer the panel shows (then also: calculating, and whether it is the newest linked picture)")], &[]),
        )),
        app_only(tool(
            "thumbnail",
            "A variation's small picture",
            "Called by mb3d's picture panel, not by the assistant: the small picture of a variation (a parameter file of a variations folder).",
            schema(&[("file", "string", "the variation's parameter file")], &["file"]),
        )),
    ]
    .into_iter()
    .chain(more::tools())
    .collect())
}

fn arg_str<'a>(a: &'a Value, k: &str) -> Option<&'a str> {
    a.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty())
}

fn arg_num(a: &Value, k: &str) -> Option<f64> {
    a.get(k).and_then(Value::as_f64).filter(|v| v.is_finite())
}

/// `file: "window"`: the scene open in the program's window now (with
/// what is changed there but not calculated yet), saved by the window as
/// `remote::window_file()`; when no window answers, the last picture
/// calculated in it (the History), with a note saying so.
fn window_file(a: &Value) -> Result<(Value, Option<String>), String> {
    let in_window = a.get("in_window").and_then(Value::as_bool).unwrap_or(false);
    if in_window || !arg_str(a, "file").is_some_and(|f| f.eq_ignore_ascii_case("window")) {
        return Ok((a.clone(), None));
    }
    let (path, note) = match crate::remote::request(&crate::remote::Action::Scene) {
        // (the path, then what is not calculated yet)
        Ok((t, _)) => {
            let (p, rest) = t.split_once('\n').unwrap_or((t.as_str(), ""));
            let rest = rest.trim();
            (p.to_string(), (!rest.is_empty()).then(|| format!("The program's window now ({p}):\n{rest}")))
        }
        Err(e) => {
            let last = crate::history::list().into_iter().find(|e| matches!(e.action, crate::history::Action::Calc));
            let Some(last) = last else {
                return Err(format!("{e}; and nothing was calculated in the program yet"));
            };
            let p = last.path.display().to_string();
            let n = format!("Not the open window ({e}): used the last picture calculated in the program, {p}. Changes made in the window since then are not in it.");
            (p, Some(n))
        }
    };
    let mut fields: Vec<(String, Value)> = match a {
        Value::Obj(f) => f.iter().filter(|(k, _)| k != "file").cloned().collect(),
        _ => Vec::new(),
    };
    fields.push(("file".into(), s(path)));
    Ok((Value::Obj(fields), note))
}

/// The whole scene for the panel's setting tabs: its text and the view
/// angles (`rotation`).
fn panel_scene(sc: &Scene) -> Vec<(&'static str, Value)> {
    let mut v = vec![("scene", s(sc.to_text()))];
    if let Some(r) = view_angles(sc) {
        v.push(("rotation", Value::Arr(r.iter().map(|x| Value::Num((x * 100.0).round() / 100.0)).collect())));
    }
    v
}

/// The file is the open window's scene (`file: "window"`, resolved).
fn is_window(file: &str) -> bool {
    Path::new(file) == crate::remote::window_file()
}

/// The newest linked picture given out (its answer's text), kept in a
/// file of the window's folder: an assistant's app can run several
/// `mb3d mcp` at once (Claude's desktop app: one for the assistant's
/// calls, one for the panels'), and all must agree.
fn newest_linked() -> Option<String> {
    std::fs::read_to_string(crate::remote::folder().join("linked.txt")).ok().filter(|t| !t.trim().is_empty())
}

fn set_newest_linked(t: &str) {
    let dir = crate::remote::folder();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let tmp = dir.join(format!("linked-{}.tmp", std::process::id()));
    if std::fs::write(&tmp, t).is_ok() {
        let _ = std::fs::rename(&tmp, dir.join("linked.txt"));
    }
}

/// A linked picture given out: its panel is the one that follows the
/// window from now on (`window_state` tells the older ones).
fn linked_picture(content: &[Value]) {
    if let Some(t) = content.first().and_then(|c| c.get("text")).and_then(Value::as_str) {
        set_newest_linked(t);
    }
}

/// `window` with action status: whether the program is open, whether it
/// calculates, and what is changed in it but not calculated yet.
fn window_status() -> String {
    let st = match crate::remote::window_state() {
        Ok(st) => st,
        Err(e) => {
            let mut c = e.chars();
            return format!("{}{}.", c.next().map(|f| f.to_uppercase().collect::<String>()).unwrap_or_default(), c.as_str());
        }
    };
    let mut t = format!("The Mandelbulb3D window is open{}.", if st.calculating { " and calculates a picture now" } else { "" });
    match crate::remote::request(&crate::remote::Action::Scene) {
        Ok((r, _)) => {
            let rest = r.split_once('\n').map_or("", |(_, rest)| rest).trim();
            if !rest.is_empty() {
                t.push('\n');
                t.push_str(rest);
            }
            t.push_str("\nIts scene: describe_scene with file: \"window\".");
        }
        Err(e) => t.push_str(&format!("\nIt did not tell its scene: {e}.")),
    }
    t
}

/// What the panel is told about the picture's file: `window` (and that it
/// is linked to the open program) for the window's scene.
fn panel_file(file: &str) -> Vec<(&'static str, Value)> {
    if is_window(file) { vec![("file", s("window")), ("linked", Value::Bool(true))] } else { vec![("file", s(file))] }
}

fn load(file: &str) -> Result<(Scene, Vec<String>), String> {
    let p = Path::new(file);
    if !p.is_file() {
        return Err(format!("{file}: no such file"));
    }
    crate::animfile::load_scene(p)
}

/// A name usable as a file name.
fn clean(name: &str) -> String {
    let n: String = name.chars().map(|c| if "/\\:*?\"<>|".contains(c) || c.is_control() { '_' } else { c }).collect();
    let n = n.trim().trim_matches('.').to_string();
    if n.is_empty() { "picture".into() } else { n.chars().take(100).collect() }
}

/// A path in the output folder that does not exist yet.
fn free_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let p = dir.join(format!("{stem}.{ext}"));
    if !p.exists() {
        return p;
    }
    (2..10_000).map(|i| dir.join(format!("{stem} {i}.{ext}"))).find(|p| !p.exists()).unwrap_or(p)
}

fn stem_of(file: &str) -> String {
    Path::new(file).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "picture".into())
}

/// A tool's answer with what the picture panel is told beside it
/// (`_meta`; the assistant gets the same content as before).
fn call_with_meta(opt: &Options, name: &str, a: &Value) -> Result<(Vec<Value>, Option<Value>), String> {
    match name {
        "render" => {
            let file = arg_str(a, "file").ok_or("file is missing")?;
            let (sc, _) = load(file)?;
            let ctl = controls(&sc);
            let extra = panel_scene(&sc);
            let c = render_scene(opt, sc, a, file, true)?;
            if is_window(file) {
                linked_picture(&c);
            }
            let mut m = vec![("kind", s("picture")), ("controls", ctl)];
            m.extend(panel_file(file));
            m.extend(extra);
            Ok((c, Some(panel_meta(m))))
        }
        "variations" => variations(opt, a).map(|(c, m)| (c, Some(m))),
        "adjust" => adjust(opt, a).map(|(c, m)| (c, Some(m))),
        "thumbnail" => thumbnail(opt, a).map(|c| (c, None)),
        "window" | "navigator" => {
            let c = call(opt, name, a)?;
            let action = arg_str(a, "action").unwrap_or("").to_ascii_lowercase();
            Ok(match action.as_str() {
                "status" => (c, Some(panel_meta(vec![("kind", s("status"))]))),
                // changes put into the window: its picture, linked
                "apply" | "set" if a.get("calculate").and_then(Value::as_bool) == Some(false) => (c, Some(panel_meta(vec![("kind", s("status"))]))),
                "apply" | "set" => {
                    linked_picture(&c);
                    (c, Some(panel_meta(vec![("kind", s("picture")), ("file", s("window")), ("linked", Value::Bool(true))])))
                }
                _ => (c, Some(panel_meta(vec![("kind", s("navigator"))]))),
            })
        }
        _ => call(opt, name, a).map(|c| (c, None)),
    }
}

fn call(opt: &Options, name: &str, a: &Value) -> Result<Vec<Value>, String> {
    match name {
        "describe_scene" => {
            let file = arg_str(a, "file").ok_or("file is missing")?;
            let (sc, notes) = load(file)?;
            let mut t = format!("{file}\n{} x {} pixels; formulas: {}\n\n", sc.width, sc.height, formulas(&sc));
            for n in notes {
                t.push_str(&format!("note: {n}\n"));
            }
            if let Some([x, y, z]) = view_angles(&sc) {
                t.push_str(&format!("view angles: rotation = {x:.2}, {y:.2}, {z:.2} (degrees; change them with `rotation` to turn the view)\n"));
            }
            t.push_str(&sc.to_text());
            Ok(vec![text(&t)])
        }
        "change_scene" if a.get("in_window").and_then(Value::as_bool).unwrap_or(false) => {
            if a.get("scene").and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty()) {
                return Err("in_window takes `changes` (key = value lines), not a whole `scene`".into());
            }
            let changes = arg_str(a, "changes").ok_or("in_window needs `changes`: key = value lines")?;
            let (t, pic) = crate::remote::request(&crate::remote::Action::Apply { changes: changes.to_string(), calculate: true })?;
            let mut out = vec![text(&t)];
            if let Some(jpg) = pic {
                out.push(obj([("type", s("image")), ("data", s(json::base64(&jpg))), ("mimeType", s("image/jpeg"))]));
            }
            Ok(out)
        }
        "change_scene" => {
            let file = arg_str(a, "file").ok_or("file is missing")?;
            let (sc, _) = load(file)?;
            let before = sc.to_text();
            let changed = match (a.get("scene").and_then(Value::as_str), a.get("changes").and_then(Value::as_str)) {
                (Some(text), _) if !text.trim().is_empty() => Scene::parse(text)?,
                (_, Some(changes)) => sc.apply(changes)?,
                _ => return Err("give `changes` (key = value lines) or `scene` (the whole edited scene text)".into()),
            };
            let after = changed.to_text();
            let diff: Vec<&str> = after.lines().filter(|l| !before.lines().any(|b| b == *l)).collect();
            std::fs::create_dir_all(&opt.output).map_err(|e| format!("{}: {e}", opt.output.display()))?;
            let stem = clean(arg_str(a, "name").map(String::from).as_deref().unwrap_or(&format!("{} changed", stem_of(file))));
            let p = free_path(&opt.output, &stem, "m3p");
            std::fs::write(&p, crate::m3p::write(&changed)).map_err(|e| format!("{}: {e}", p.display()))?;
            let t = if diff.is_empty() {
                format!("Saved {} (no setting changed: check the keys with describe_scene).", p.display())
            } else {
                format!("Saved {}\nChanged:\n{}", p.display(), diff.join("\n"))
            };
            Ok(vec![text(&t)])
        }
        "render" => render(opt, a),
        "save" => save(a),
        "animate" => animate(opt, a),
        "window_state" => {
            // (read from the window's state file: nothing asked of it)
            let st = crate::remote::window_state()?;
            let Some(panel) = arg_str(a, "panel") else {
                return Ok(vec![text(&st.fingerprint)]);
            };
            // (a picture of an earlier session: linked while there is no
            // newer one)
            let newest = match newest_linked() {
                Some(n) => panel.contains(n.as_str()),
                None => {
                    set_newest_linked(panel);
                    true
                }
            };
            Ok(vec![text(&format!("{}\ncalculating = {}\nnewest = {newest}", st.fingerprint, st.calculating))])
        }
        "scene_guide" => Ok(vec![text(GUIDE)]),
        "formula_help" => formula_help(a),
        "preview_folder" => preview_folder(opt, a),
        "variations" => variations(opt, a).map(|(c, _)| c),
        "recent_pictures" => {
            let n = arg_num(a, "count").unwrap_or(10.0).clamp(1.0, 100.0) as usize;
            let mut lines = Vec::new();
            for e in crate::history::list().into_iter().take(n) {
                let what = match e.action {
                    crate::history::Action::Calc => "calculated",
                    crate::history::Action::Open => "opened",
                    crate::history::Action::Save => "saved",
                };
                lines.push(format!("{} UTC  {what}  {}", e.when(), e.path.display()));
            }
            Ok(vec![text(&if lines.is_empty() { "Nothing in the History yet.".into() } else { lines.join("\n") })])
        }
        "window" | "navigator" if arg_str(a, "action").is_some_and(|x| x.eq_ignore_ascii_case("status")) => Ok(vec![text(&window_status())]),
        "window" | "navigator" => {
            let action = crate::remote::Action::parse(a)?;
            let (mut t, pic) = crate::remote::request(&action)?;
            if matches!(action, crate::remote::Action::Apply { calculate: false, .. }) {
                // (the window's answer is its scene's fingerprint, for the panel)
                t = "Put into the fields of the program's window, not calculated yet (action calculate does it).".into();
            }
            let mut out = vec![text(&t)];
            if let Some(png) = pic {
                out.push(obj([("type", s("image")), ("data", s(json::base64(&png))), ("mimeType", s("image/jpeg"))]));
            }
            Ok(out)
        }
        "recent_log" => {
            let n = arg_num(a, "lines").unwrap_or(40.0).clamp(1.0, 500.0) as usize;
            let kind = arg_str(a, "kind");
            let mut out: Vec<String> = Vec::new();
            for (_, p) in crate::log::days() {
                let mut day: Vec<String> = crate::log::read(&p).into_iter().filter(|e| kind.is_none_or(|k| e.kind == k)).map(|e| e.line()).collect();
                day.append(&mut out);
                out = day;
                if out.len() >= n {
                    break;
                }
            }
            let skip = out.len().saturating_sub(n);
            Ok(vec![text(&if out.is_empty() { "The log is empty.".into() } else { out[skip..].join("\n") })])
        }
        _ => more::call(opt, name, a).unwrap_or_else(|| Err(format!("unknown tool {name}"))),
    }
}

/// The scene's view as the angles of the `rotation` key, when they give
/// back the same view (checked).
pub(crate) fn view_angles(sc: &Scene) -> Option<[f64; 3]> {
    // (the inverse of math::vgrads_from_angles: its rows are
    // [c3 c2, -s3 c2, -s2], [.., .., -c2 s1], [.., .., c2 c1])
    let m = crate::math::normalise_matrix_to(1.0, &sc.vgrads);
    let ay = (-m[0][2]).clamp(-1.0, 1.0).asin();
    if ay.cos().abs() < 1e-9 {
        return None;
    }
    let ax = (-m[1][2]).atan2(m[2][2]);
    let az = (-m[0][1]).atan2(m[0][0]);
    let a = [ax, ay, az];
    let deg = a.map(f64::to_degrees);
    let back = crate::math::vgrads_from_angles(a[0], a[1], a[2]);
    let n1 = crate::math::normalise_matrix_to(1.0, &sc.vgrads);
    let n2 = crate::math::normalise_matrix_to(1.0, &back);
    let same = (0..3).all(|i| (0..3).all(|j| (n1[i][j] - n2[i][j]).abs() < 1e-6));
    same.then_some(deg)
}

fn formula_help(a: &Value) -> Result<Vec<Value>, String> {
    match arg_str(a, "name") {
        None => {
            let built: Vec<&str> = crate::formulas::Formula::all_names().to_vec();
            let custom = crate::formulas::list_custom();
            Ok(vec![text(&format!(
                "Built-in formulas: {}\n\nFormulas from the formula folder ({}):\n{}",
                built.join(", "),
                custom.len(),
                custom.join(", ")
            ))])
        }
        Some(name) => {
            let f = crate::formulas::lookup(name)?;
            let opts = f.options();
            let lines: Vec<String> = opts.iter().map(|(k, v)| format!("{k} = {v}")).collect();
            Ok(vec![text(&format!(
                "{}: {}\nIn a [formula] section: name = {}, iterations = N, and these values:\n{}",
                f.name(),
                if lines.is_empty() { "no values to set".to_string() } else { format!("{} values", lines.len()) },
                f.name(),
                lines.join("\n")
            ))])
        }
    }
}

fn preview_folder(opt: &Options, a: &Value) -> Result<Vec<Value>, String> {
    let folder = arg_str(a, "folder").ok_or("folder is missing")?;
    let n = arg_num(a, "count").unwrap_or(12.0).clamp(1.0, 24.0) as usize;
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(folder)
        .map_err(|e| format!("{folder}: {e}"))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && matches!(p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).as_deref(), Some("m3p" | "m3i" | "m3s" | "txt" | "fract")))
        .map(|p| (std::fs::metadata(&p).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), p))
        .collect();
    if files.is_empty() {
        return Err(format!("no parameter files (.m3p, .m3i, .m3s, .txt) in {folder}"));
    }
    files.sort_by(|x, y| y.0.cmp(&x.0));
    files.truncate(n);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let (tw, th) = (200usize, 150usize);
    let cols = 4usize.min(files.len());
    let rows = files.len().div_ceil(cols);
    let (sw, sh) = (cols * (tw + 6) + 6, rows * (th + 6) + 6);
    let mut sheet = vec![32u8; sw * sh * 3];
    let mut lines = Vec::new();
    let t0 = Instant::now();
    for (i, (_, p)) in files.iter().enumerate() {
        if t0.elapsed() > Duration::from_secs(opt.max_secs) {
            lines.push(format!("{:2}. (not previewed: the time limit was reached)", i + 1));
            continue;
        }
        let shown = load(&p.to_string_lossy()).and_then(|(sc, _)| {
            let f = (tw as f64 / sc.width.max(1) as f64).min(th as f64 / sc.height.max(1) as f64);
            let (w, h) = (((sc.width as f64 * f).round() as usize).max(2), ((sc.height as f64 * f).round() as usize).max(2));
            crate::mutagen::preview(&sc, w, h, false, threads)
        });
        let (x0, y0) = (6 + (i % cols) * (tw + 6), 6 + (i / cols) * (th + 6));
        match shown {
            Ok((rgb, w, h)) => {
                let (ox, oy) = (x0 + (tw - w.min(tw)) / 2, y0 + (th - h.min(th)) / 2);
                for y in 0..h.min(th) {
                    let d = ((oy + y) * sw + ox) * 3;
                    let s = y * w * 3;
                    sheet[d..d + w.min(tw) * 3].copy_from_slice(&rgb[s..s + w.min(tw) * 3]);
                }
                lines.push(format!("{:2}. {}", i + 1, p.display()));
            }
            Err(e) => lines.push(format!("{:2}. {} (no preview: {e})", i + 1, p.display())),
        }
    }
    let t = format!("{} files, numbered left to right, top to bottom:\n{}", files.len(), lines.join("\n"));
    Ok(vec![text(&t), image(&sheet, sw, sh)])
}

fn formulas(sc: &Scene) -> String {
    let v: Vec<String> = sc.formulas.iter().filter(|f| f.iterations > 0).map(|f| format!("{} x{}", f.formula.name(), f.iterations)).collect();
    v.join(" + ")
}

fn render(opt: &Options, a: &Value) -> Result<Vec<Value>, String> {
    let file = arg_str(a, "file").ok_or("file is missing")?;
    let (sc, _) = load(file)?;
    render_scene(opt, sc, a, file, true)
}

/// The scene at the size `render` is asked for: the file's, a preview's
/// (640 wide), or `width`/`height` (MB3D's own scaling keeps the look);
/// above the limit for assistants only with `confirm_large`.
fn sized(opt: &Options, mut sc: Scene, a: &Value) -> Result<Scene, String> {
    let preview = a.get("preview").and_then(Value::as_bool).unwrap_or(false);
    let (w0, h0) = (sc.width.max(1) as f64, sc.height.max(1) as f64);
    // the size: the file's, a preview's, or the one asked for (MB3D's own
    // scaling keeps the picture's look)
    let (w, h) = match (preview, arg_num(a, "width"), arg_num(a, "height")) {
        (true, _, _) => {
            let f = (640.0 / w0).min(1.0);
            ((w0 * f).round(), (h0 * f).round())
        }
        (false, Some(w), Some(h)) => (w.round(), h.round()),
        (false, Some(w), None) => (w.round(), (h0 * w / w0).round()),
        (false, None, Some(h)) => ((w0 * h / h0).round(), h.round()),
        (false, None, None) => (w0, h0),
    };
    if !(16.0..=32768.0).contains(&w) || !(16.0..=32768.0).contains(&h) {
        return Err(format!("{w} x {h} pixels is not a picture size (16 to 32768)"));
    }
    if (w * h) as u64 > opt.max_pixels && !agreed(a, &format!("Render a picture of {w} x {h} pixels ({:.0} megapixels)? It can take long.", w * h / 1e6))? {
        return Err(format!(
            "{w} x {h} pixels is above the limit of {} megapixels set for assistants: ask the user whether to render it, then pass confirm_large: true.",
            opt.max_pixels / 1_000_000
        ));
    }
    if (w, h) != (w0, h0) {
        sc.scale_image(w / w0);
        sc.width = w as i32;
        sc.height = h as i32;
    }
    Ok(sc)
}

/// Renders a scene as `render` does; `save`: the PNG into the output
/// folder (the panel's quick pictures are not kept).
fn render_scene(opt: &Options, sc: Scene, a: &Value, file: &str, save: bool) -> Result<Vec<Value>, String> {
    let preview = a.get("preview").and_then(Value::as_bool).unwrap_or(false);
    let sc = sized(opt, sc, a)?;
    std::fs::create_dir_all(&opt.output).map_err(|e| format!("{}: {e}", opt.output.display()))?;
    let t0 = Instant::now();
    let limit = Duration::from_secs(opt.max_secs);
    let cancel = || t0.elapsed() > limit || cancelled();
    let mc = a.get("montecarlo").and_then(Value::as_bool).unwrap_or(false);
    let mut how = String::new();
    let rgb = if mc {
        let (rgb, h) = montecarlo(&sc, a, preview, &cancel)?;
        how = h;
        rgb
    } else {
        let (p, g) = crate::render::calculate_with(&sc, &|d, n| progress(d, n, "calculating the picture"), &crate::render::no_stage, &cancel, 2, None, None)?;
        if cancel() {
            return Err(format!("stopped after the time limit of {} minutes set for assistants", opt.max_secs / 60));
        }
        crate::render::paint(&sc, &p, &g)
    };
    let secs = t0.elapsed().as_secs_f64();
    let (pw, ph) = (sc.width as usize, sc.height as usize);
    #[cfg(feature = "gpu")]
    let on = if mc { how.clone() } else if crate::gpu::enabled() { format!(" ({})", crate::gpu::last_status()) } else { " (on the CPU)".to_string() };
    #[cfg(not(feature = "gpu"))]
    let on = if mc { how.clone() } else { " (on the CPU)".to_string() };
    let t = if save {
        let default_stem = format!("{} {pw}x{ph}{}{}", stem_of(file), if mc { " montecarlo" } else { "" }, if preview { " preview" } else { "" });
        let stem = clean(arg_str(a, "name").unwrap_or(&default_stem));
        let path = free_path(&opt.output, &stem, "png");
        crate::png::write_rgb(&path.to_string_lossy(), pw, ph, &rgb).map_err(|e| format!("{}: {e}", path.display()))?;
        format!("Rendered {pw} x {ph} in {secs:.1} s{on}; saved as {}", path.display())
    } else {
        format!("Rendered {pw} x {ph} in {secs:.1} s{on}")
    };
    crate::log::info("mcp", &t);
    Ok(vec![text(&t), image(&rgb, pw, ph)])
}

/// The threads for the assistant's long calculations: all cores but two,
/// so the user's computer stays usable.
fn worker_threads() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get()).saturating_sub(2).max(1)
}

/// `render` with `montecarlo`: passes of MB3D's Monte Carlo renderer until
/// `rays` per pixel on average (or the time limit, after the first pass),
/// painted with the scene's finishing; the noise filtered unless `denoise`
/// is false. The picture and how it went (for the answer).
fn montecarlo(sc: &Scene, a: &Value, preview: bool, cancel: &(dyn Fn() -> bool + Sync)) -> Result<(Vec<u8>, String), String> {
    let rays = arg_num(a, "rays").unwrap_or(if preview { 16.0 } else { 64.0 }).clamp(1.0, 4096.0);
    let (w, h) = (sc.width.max(1) as usize, sc.height.max(1) as usize);
    let threads = worker_threads();
    let mut img = crate::mc::McImage::new(w, h);
    let mut stopped = false;
    loop {
        match crate::mc::pass(sc, &mut img, threads, &|_, _| {}, cancel) {
            Ok(()) => {}
            Err(e) if e == "cancelled" => stopped = true,
            Err(e) => return Err(e),
        }
        if img.passes == 0 {
            return Err("stopped by the time limit set for assistants before the first Monte Carlo pass was done: try a smaller picture".into());
        }
        if stopped || cancel() || img.stats().avg_rays >= rays {
            break;
        }
        progress(img.stats().avg_rays as usize, rays as usize, "path tracing (rays per pixel)");
    }
    let mut rgb = crate::mc::paint_finished(&img, sc);
    let denoise = a.get("denoise").and_then(Value::as_bool).unwrap_or(true);
    if denoise {
        rgb = crate::denoise::dct_denoise(&rgb, w, h, crate::mc::noise_sigma(&img), threads);
    }
    let st = img.stats();
    let how = format!(
        " with Monte Carlo: {} passes, {:.0} rays per pixel{}{}",
        img.passes,
        st.avg_rays,
        if denoise { ", noise filtered" } else { "" },
        if stopped || st.avg_rays < rays { " (stopped by the time limit before the rays asked for)" } else { "" }
    );
    Ok((rgb, how))
}

/// RGB, 8 bits per channel, of a picture file.
fn picture_rgb(path: &Path) -> Result<(Vec<u8>, usize, usize), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let img = crate::image::decode(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    let sh = if img.deep { 8 } else { 0 };
    let rgb = img.data.iter().flat_map(|p| [(p[0] >> sh) as u8, (p[1] >> sh) as u8, (p[2] >> sh) as u8]).collect();
    Ok((rgb, img.width, img.height))
}

/// A path with the user's home folder written as `~`, `%USERPROFILE%` or
/// `$HOME` at its start made whole.
fn home_path(p: &str) -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from);
    for prefix in ["~", "%USERPROFILE%", "%userprofile%", "$HOME"] {
        if let (Some(rest), Some(h)) = (p.strip_prefix(prefix), home.as_ref()) {
            if rest.is_empty() || rest.starts_with(['/', '\\']) {
                return h.join(rest.trim_start_matches(['/', '\\']));
            }
        }
    }
    PathBuf::from(p)
}

fn ext_of(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// The `save` tool: a picture or scene copied (converted when the kind
/// differs) to the place the user named. Only pictures and parameter
/// files are written, never over an existing file without `overwrite`.
fn save(a: &Value) -> Result<Vec<Value>, String> {
    let file = arg_str(a, "file").ok_or("file is missing")?;
    let to = arg_str(a, "to").ok_or("to is missing: the folder or file name the user wants")?;
    let src = Path::new(file);
    if !src.is_file() {
        return Err(format!("{file}: no such file"));
    }
    let picture = matches!(ext_of(src).as_str(), "png" | "jpg" | "jpeg" | "bmp");
    let mut dest = home_path(to);
    if dest.is_dir() {
        // (into a folder: under the file's own name; the open program's
        // scene is called "window": give a file name for another)
        dest = dest.join(src.file_name().unwrap_or_default());
        if dest.extension().is_none() || (!picture && ext_of(&dest) != "m3p") {
            dest.set_extension(if picture { "png" } else { "m3p" });
        }
    }
    if let Some(f) = arg_str(a, "format") {
        dest.set_extension(f.trim_start_matches('.').to_ascii_lowercase());
    }
    if dest.extension().is_none() {
        dest.set_extension(if picture { "png" } else { "m3p" });
    }
    let ext = ext_of(&dest);
    let parent = dest.parent().filter(|p| !p.as_os_str().is_empty()).ok_or("give a full path (a folder or a file name with its folder)")?;
    if !parent.is_dir() {
        return Err(format!("{}: no such folder (it is not created: ask the user for an existing one)", parent.display()));
    }
    if dest.exists() && !a.get("overwrite").and_then(Value::as_bool).unwrap_or(false) {
        return Err(format!("{} exists already: ask the user whether to replace it, then pass overwrite: true (or choose another name)", dest.display()));
    }
    let done = match ext.as_str() {
        "png" | "jpg" | "jpeg" => {
            if !picture {
                return Err(format!("{file} is a scene, not a picture: render it first (render), then save the picture"));
            }
            if ext_of(src) == ext || (ext_of(src) == "jpeg" && ext == "jpg") || (ext_of(src) == "jpg" && ext == "jpeg") {
                std::fs::copy(src, &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
            } else {
                let (rgb, w, h) = picture_rgb(src)?;
                if ext == "png" {
                    crate::png::write_rgb(&dest.to_string_lossy(), w, h, &rgb).map_err(|e| format!("{}: {e}", dest.display()))?;
                } else {
                    std::fs::write(&dest, crate::jpeg::encode(w, h, &rgb, 92)).map_err(|e| format!("{}: {e}", dest.display()))?;
                }
            }
            "picture"
        }
        "m3p" => {
            if picture {
                return Err(format!("{file} is a picture; an .m3p is a scene: give its parameter file (or `window`)"));
            }
            let (sc, _) = load(file)?;
            std::fs::write(&dest, crate::m3p::write(&sc)).map_err(|e| format!("{}: {e}", dest.display()))?;
            "scene"
        }
        other => return Err(format!("cannot save as .{other}: png, jpg or m3p")),
    };
    crate::log::info("mcp", &format!("saved {file} as {}", dest.display()));
    Ok(vec![text(&format!("Saved the {done} as {}", dest.display()))])
}

/// The axis of `animate`'s turntable: `view` the view's vertical axis (the
/// program's Turntable button), `x`/`y`/`z` the fractal's own. By default
/// the axis the scene's ground plane or cloud layer lies across (they lie
/// flat in the scene's world: that is its up), else the fractal's z axis
/// when it points up in the picture at all (Mandelbulb-like formulas are
/// built around z; boxes look alike around any axis), else the axis
/// nearest to the picture's up: a view from above turns the object around
/// itself instead of tumbling it.
fn orbit_axis(sc: &Scene, asked: Option<&str>) -> Result<crate::autopilot::OrbitAxis, String> {
    use crate::autopilot::OrbitAxis;
    Ok(match asked.map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("view") => OrbitAxis::Yaw,
        Some("x") => OrbitAxis::WorldX,
        Some("y") => OrbitAxis::WorldY,
        Some("z") => OrbitAxis::WorldZ,
        None | Some("auto") => {
            let flat = sc.ground.map(|g| g.axis).or(sc.clouds.map(|c| c.axis));
            if let Some(k) = flat.filter(|k| *k < 3) {
                return Ok([OrbitAxis::WorldX, OrbitAxis::WorldY, OrbitAxis::WorldZ][k as usize]);
            }
            let up = sc.vgrads[1];
            let n = (up[0] * up[0] + up[1] * up[1] + up[2] * up[2]).sqrt().max(1e-300);
            let k = if (up[2] / n).abs() > 0.3 { 2 } else { (0..3).max_by(|&i, &j| up[i].abs().total_cmp(&up[j].abs())).unwrap_or(1) };
            [OrbitAxis::WorldX, OrbitAxis::WorldY, OrbitAxis::WorldZ][k]
        }
        Some(other) => return Err(format!("axis '{other}': auto, view, x, y or z")),
    })
}

/// The `animate` tool: the frames of a flight between two scenes (MB3D's
/// linear interpolation of keyframes) or of a turntable, rendered at the
/// size asked for, saved as JPEG pictures and joined into a GIF or AVI.
fn animate(opt: &Options, a: &Value) -> Result<Vec<Value>, String> {
    let fps = arg_num(a, "fps").unwrap_or(24.0).clamp(1.0, 60.0);
    let format = arg_str(a, "format").unwrap_or("gif").to_ascii_lowercase();
    if format != "gif" && format != "avi" {
        return Err("format: gif or avi".into());
    }
    // the frames' scenes, and the animation project made of keyframes
    let mut project: Option<crate::anim::Animation> = None;
    let (scenes, file): (Vec<Scene>, String) = if let Some(p) = arg_str(a, "project") {
        let af = crate::animfile::load(&home_path(p))?;
        let n = af.anim.frame_count();
        if n < 2 {
            return Err("the animation has fewer than 2 frames".into());
        }
        ((0..n).map(|i| af.anim.frame_scene(i)).collect::<Result<_, _>>()?, p.to_string())
    } else {
        let file = arg_str(a, "file").ok_or("file is missing (or give project)")?;
        let (start, _) = load(file)?;
        let n = arg_num(a, "frames").unwrap_or(48.0).round().clamp(2.0, 600.0) as usize;
        let v: Vec<Scene> = if a.get("orbit").and_then(Value::as_bool).unwrap_or(false) {
            let keys = crate::autopilot::orbit_keyframes_axis(&start, 4, 1, [0.0; 3], orbit_axis(&start, arg_str(a, "axis"))?);
            let k = keys.len().max(1);
            (0..n)
                .map(|i| {
                    let pos = i as f64 * k as f64 / n as f64;
                    let j = (pos.floor() as usize).min(k - 1);
                    crate::anim::interpolate_linear(&keys[j].scene, &keys[(j + 1) % k].scene, pos - j as f64)
                })
                .collect()
        } else if let Some(Value::Arr(keys)) = a.get("keyframes") {
            let anim = keyframe_animation(&start, keys, a)?;
            let v = (0..anim.frame_count()).map(|i| anim.frame_scene(i)).collect::<Result<_, _>>()?;
            project = Some(anim);
            v
        } else if let Some(to) = arg_str(a, "to") {
            let (end, _) = load(to)?;
            (0..n).map(|i| crate::anim::interpolate_linear(&start, &end, i as f64 / (n - 1) as f64)).collect()
        } else {
            return Err("give `to` (the scene to fly to, e.g. made with change_scene), `keyframes`, or orbit: true".into());
        };
        (v, file.to_string())
    };
    let file = file.as_str();
    let n = scenes.len();
    if n < 2 {
        return Err("fewer than 2 frames".into());
    }
    if n > 3000 {
        return Err(format!("{n} frames are too many for an assistant's animation (at most 3000)"));
    }
    // the size: `width` (default 480), the proportions of the scene
    let (w0, h0) = (scenes[0].width.max(1) as f64, scenes[0].height.max(1) as f64);
    let w = arg_num(a, "width").unwrap_or(480.0).round().clamp(32.0, 7680.0);
    let h = (h0 * w / w0).round().max(16.0);
    let total = n as f64 * w * h;
    if total > 60e6 && !agreed(a, &format!("Render an animation of {n} frames of {w} x {h} pixels? It can take long."))? {
        return Err(format!(
            "{n} frames of {w} x {h} pixels are {:.0} megapixels in all, above the 60 set for assistants: ask the user, then pass confirm_large: true (or fewer frames / a smaller width)",
            total / 1e6
        ));
    }
    if format == "gif" && (n > 240 || w > 960.0) {
        return Err("a GIF this long or wide gets huge: use format: avi, or at most 240 frames and 960 pixels".into());
    }
    let stem = clean(arg_str(a, "name").map(String::from).as_deref().unwrap_or(&format!("{} animation", stem_of(file))));
    let dir = (1..10_000)
        .map(|i| opt.output.join(if i == 1 { format!("{stem} frames") } else { format!("{stem} frames {i}") }))
        .find(|d| !d.exists())
        .ok_or("no free folder name for the frames")?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let t0 = Instant::now();
    let limit = Duration::from_secs(opt.max_secs);
    let cancel = || t0.elapsed() > limit || cancelled();
    let mut files = Vec::new();
    let mut gif_frames: Vec<Vec<u8>> = Vec::new();
    let mut middle: Option<(Vec<u8>, usize, usize)> = None;
    let mut quarter: Option<(Vec<u8>, usize, usize)> = None;
    for (i, mut sc) in scenes.into_iter().enumerate() {
        if cancel() {
            break;
        }
        progress(i, n, "rendering the frames");
        let f = w / sc.width.max(1) as f64;
        if (f - 1.0).abs() > 1e-9 {
            sc.scale_image(f);
        }
        sc.width = w as i32;
        sc.height = h as i32;
        let (p, g) = crate::render::calculate_with(&sc, &|_, _| {}, &crate::render::no_stage, &cancel, 2, None, None)?;
        if cancel() {
            break;
        }
        let rgb = crate::render::paint(&sc, &p, &g);
        let (pw, ph) = (sc.width as usize, sc.height as usize);
        let path = dir.join(format!("frame{:04}.jpg", i + 1));
        std::fs::write(&path, crate::jpeg::encode(pw, ph, &rgb, 92)).map_err(|e| format!("{}: {e}", path.display()))?;
        files.push(path);
        if i == n / 2 {
            middle = Some((rgb.clone(), pw, ph));
        }
        if i == n / 4 && n >= 4 {
            quarter = Some((rgb.clone(), pw, ph));
        }
        if format == "gif" {
            gif_frames.push(rgb);
        }
    }
    if files.len() < 2 {
        return Err(format!("stopped by the time limit of {} minutes set for assistants after {} frames: fewer frames or a smaller width", opt.max_secs / 60, files.len()));
    }
    let video = free_path(&opt.output, &stem, &format);
    if format == "gif" {
        let (pw, ph) = (w as usize, h as usize);
        let frames: Vec<crate::gif::Frame> = gif_frames.iter().map(|rgb| crate::gif::Frame { rgb, w: pw, h: ph }).collect();
        let delay = (100.0 / fps).round().clamp(2.0, 100.0) as u16;
        std::fs::write(&video, crate::gif::encode_animation(&frames, delay)).map_err(|e| format!("{}: {e}", video.display()))?;
    } else {
        crate::video::frames_to_avi(&files, fps, &video, &|_, _| {}, &|| false)?;
    }
    let saved = match &project {
        Some(anim) => {
            let p = free_path(&opt.output, &stem, "m3a");
            crate::animfile::save(&p, anim, &[])?;
            format!(" The keyframes are saved as {} (opens in the program's Animation window).", p.display())
        }
        None => String::new(),
    };
    let secs = t0.elapsed().as_secs_f64();
    let cut = if files.len() < n { format!(" (stopped by the time limit after {} of {n} frames)", files.len()) } else { String::new() };
    let t = format!(
        "Made {} with {} frames of {w} x {h} at {fps} frames per second in {secs:.0} s{cut}; the frames are in {}. The pictures are the frames at a quarter and at the middle of it.{saved}",
        video.display(),
        files.len(),
        dir.display()
    );
    crate::log::info("mcp", &t);
    let mut out = vec![text(&t)];
    for (rgb, pw, ph) in [quarter, middle].into_iter().flatten() {
        out.push(image(&rgb, pw, ph));
    }
    Ok(out)
}

/// The animation of `start` and the `keyframes` after it (each changes on
/// the keyframe before, or a file, and the frames to reach it).
fn keyframe_animation(start: &Scene, keys: &[Value], a: &Value) -> Result<crate::anim::Animation, String> {
    use crate::anim::{Animation, Interpolation, Keyframe};
    if keys.is_empty() || keys.len() > 100 {
        return Err("keyframes: 1 to 100 keyframes after the first".into());
    }
    let mut anim = Animation {
        interpolation: match arg_str(a, "interpolation").map(str::to_ascii_lowercase).as_deref() {
            Some("linear") => Interpolation::Linear,
            Some("catmull_rom" | "catmull-rom" | "spline") => Interpolation::CatmullRom,
            _ => Interpolation::Bezier,
        },
        looped: a.get("loop").and_then(Value::as_bool).unwrap_or(false),
        name: "AI animation".into(),
        ..Default::default()
    };
    anim.set_size_from(start);
    let mut scenes = vec![start.clone()];
    let mut counts = Vec::new();
    for (i, k) in keys.iter().enumerate() {
        let prev = scenes.last().unwrap().clone();
        let mut sc = match arg_str(k, "file") {
            Some(f) => {
                let mut sc = load(f)?.0;
                sc.scale_image(start.width.max(1) as f64 / sc.width.max(1) as f64);
                sc
            }
            None => prev,
        };
        if let Some(c) = arg_str(k, "changes") {
            sc = sc.apply(c).map_err(|e| format!("keyframe {}: {e}", i + 2))?;
        }
        if arg_str(k, "file").is_none() && arg_str(k, "changes").is_none() {
            return Err(format!("keyframe {}: give changes or file", i + 2));
        }
        counts.push(arg_num(k, "frames").unwrap_or(24.0).round().clamp(1.0, 600.0) as u32);
        scenes.push(sc);
    }
    // (a keyframe holds the frames from it to the next; the last of a loop
    // goes back to the first as the last step did)
    let last = *counts.last().unwrap();
    for (i, sc) in scenes.into_iter().enumerate() {
        let frames = counts.get(i).copied().unwrap_or(if anim.looped { last } else { 1 });
        anim.keyframes.push(Keyframe::new(sc, frames));
    }
    Ok(anim)
}

// ---------------------------------------------------------------------------
// the picture panel (MCP Apps): what it is told beside a result (`_meta`,
// not seen by the assistant) and the tools only it calls

/// The panel's sliders: the scene keys and their values now (0 when the
/// scene does not set them).
const CONTROLS: [&str; 4] = ["finish_exposure", "finish_warmth", "depth_fog", "zoom"];

fn controls(sc: &Scene) -> Value {
    let t = sc.to_text();
    let get = |k: &str| {
        t.lines()
            .filter_map(|l| l.split_once('='))
            .find(|(key, _)| key.trim() == k)
            .and_then(|(_, v)| v.trim().split(',').next()?.trim().parse::<f64>().ok())
            .unwrap_or(0.0)
    };
    Value::Obj(CONTROLS.iter().map(|k| (k.to_string(), Value::Num(get(k)))).collect())
}

/// The `_meta` of a result the panel shows.
fn panel_meta(fields: Vec<(&str, Value)>) -> Value {
    obj([("mb3d", Value::Obj(fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect()))])
}

/// A tool only the panel calls (`visibility: app`: the assistant does not
/// see it in apps that know MCP Apps).
fn app_only(t: Value) -> Value {
    let Value::Obj(mut fields) = t else { return t };
    fields.push(("_meta".into(), obj([("ui", obj([("resourceUri", s(VIEW_URI)), ("visibility", Value::Arr(vec![s("app")]))]))])));
    Value::Obj(fields)
}

/// The panel's sliders and a tap on its picture: the scene with those
/// values (and the camera turned to the tapped point and flown half the
/// way there), kept as the panel's own copy in the output folder
/// (`… tuned.m3p`, written over on every change; the user's file stays
/// as it is), and its quick picture.
fn adjust(opt: &Options, a: &Value) -> Result<(Vec<Value>, Value), String> {
    let file = arg_str(a, "file").ok_or("file is missing")?;
    let (mut sc, _) = load(file)?;
    // the panel's undo: a whole earlier scene (its text)
    if let Some(text) = arg_str(a, "scene") {
        sc = Scene::parse(text)?;
    }
    // linked, only the panel's own step taken back: what turns the scene
    // after it into the one before it, put on the window's scene now (what
    // was changed in the program meanwhile stays)
    if let (Some(from), Some(to)) = (arg_str(a, "undo_from"), arg_str(a, "undo_to")) {
        let lines = crate::scene_diff::assignments(&Scene::parse(from)?, &Scene::parse(to)?)?;
        if !lines.trim().is_empty() {
            sc = sc.apply(&lines)?;
        }
    }
    let mut changes = Vec::new();
    for k in CONTROLS {
        if let Some(v) = arg_num(a, k).filter(|v| v.is_finite()) {
            let v = match k {
                "finish_exposure" => v.clamp(-4.0, 4.0),
                "finish_warmth" => v.clamp(-1.0, 1.0),
                "depth_fog" => v.clamp(0.0, 255.0).round(),
                _ => v.clamp(1e-6, 1e12),
            };
            changes.push(format!("{k} = {v}"));
        }
    }
    if !changes.is_empty() {
        sc = sc.apply(&changes.join("\n"))?;
    }
    // the setting tabs: any keys (sections `[light N]`, `[formula N]`
    // change those in place)
    if let Some(more) = arg_str(a, "changes") {
        crate::remote::applicable(more)?;
        sc = sc.apply(more)?;
    }
    if let (Some(fx), Some(fy)) = (arg_num(a, "fly_x"), arg_num(a, "fly_y")) {
        if !(0.0..=1.0).contains(&fx) || !(0.0..=1.0).contains(&fy) {
            return Err("fly_x and fly_y are fractions of the picture (0 to 1)".into());
        }
        // as the iPad's double tap: turn to the point, fly half the way
        let (w, h) = (sc.width.max(1), sc.height.max(1));
        let mut nav = crate::navigate::Navigator::new(&sc);
        let fov = nav.fov();
        nav.turn((fy - 0.5) * fov, -(fx - 0.5) * fov * w as f64 / h as f64, 0.0);
        nav.fly(50.0);
        sc = nav.view(w, h);
    }
    if is_window(file) {
        return adjust_window(opt, &sc, a, file);
    }
    std::fs::create_dir_all(&opt.output).map_err(|e| format!("{}: {e}", opt.output.display()))?;
    // the panel's own copy: written over when the panel started from it
    let src = Path::new(file);
    let own = src.parent().is_some_and(|d| d == opt.output) && stem_of(file).ends_with(" tuned") && src.extension().is_some_and(|e| e == "m3p");
    let dest = if own { src.to_path_buf() } else { free_path(&opt.output, &clean(&format!("{} tuned", stem_of(file))), "m3p") };
    std::fs::write(&dest, crate::m3p::write(&sc)).map_err(|e| format!("{}: {e}", dest.display()))?;
    let ctl = controls(&sc);
    let width = arg_num(a, "width").unwrap_or(640.0).clamp(160.0, 1280.0).round();
    let args = obj([("width", Value::Num(width))]);
    let extra = panel_scene(&sc);
    let mut content = render_scene(opt, sc, &args, &dest.to_string_lossy(), false)?;
    if let Some(Value::Obj(f)) = content.first_mut() {
        if let Some((_, Value::Str(t))) = f.iter_mut().find(|(k, _)| k == "text") {
            t.push_str(&format!("; the scene is kept as {}", dest.display()));
        }
    }
    let mut m = vec![("kind", s("picture")), ("file", s(dest.display().to_string())), ("controls", ctl)];
    m.extend(extra);
    Ok((content, panel_meta(m)))
}

/// `adjust` linked to the open window: the changed global keys go into
/// its fields at once (not calculated: as if the user typed them), and
/// the quick picture is of that scene; no copy is kept. The panel gets the
/// window's fingerprint to tell its own changes from the user's.
fn adjust_window(opt: &Options, sc: &Scene, a: &Value, file: &str) -> Result<(Vec<Value>, Value), String> {
    let (window, _) = load(file)?;
    let lines = crate::scene_diff::assignments(&window, sc)?;
    let print = if lines.is_empty() {
        crate::remote::request(&crate::remote::Action::State)?.0
    } else {
        crate::remote::request(&crate::remote::Action::Apply { changes: lines, calculate: false })?.0
    };
    let width = arg_num(a, "width").unwrap_or(640.0).clamp(160.0, 1280.0).round();
    let content = render_scene(opt, sc.clone(), &obj([("width", Value::Num(width))]), file, false)?;
    let mut m = vec![("kind", s("picture")), ("controls", controls(sc)), ("fingerprint", s(print.trim()))];
    m.extend(panel_file(file));
    m.extend(panel_scene(sc));
    Ok((content, panel_meta(m)))
}

/// A variation's small picture (saved beside its parameter file by
/// `variations`), for the panel's grid. Only files of the output folder.
fn thumbnail(opt: &Options, a: &Value) -> Result<Vec<Value>, String> {
    let file = arg_str(a, "file").ok_or("file is missing")?;
    let png = Path::new(file).with_extension("png");
    let out = opt.output.canonicalize().map_err(|e| format!("{}: {e}", opt.output.display()))?;
    let real = png.canonicalize().map_err(|_| format!("{}: no picture", png.display()))?;
    if !real.starts_with(&out) {
        return Err("only pictures of the output folder".into());
    }
    let data = std::fs::read(&real).map_err(|e| format!("{}: {e}", real.display()))?;
    Ok(vec![obj([("type", s("image")), ("data", s(json::base64(&data))), ("mimeType", s("image/png"))])])
}

fn variations(opt: &Options, a: &Value) -> Result<(Vec<Value>, Value), String> {
    let file = arg_str(a, "file").ok_or("file is missing")?;
    let (sc, _) = load(file)?;
    let seed = arg_num(a, "seed").map(|v| v as u64).unwrap_or_else(|| {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1)
    });
    let dir = opt.output.join(clean(&format!("variations of {} {seed}", stem_of(file))));
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let size = 160usize;
    let ph = (size as f64 * sc.height as f64 / sc.width.max(1) as f64).round().max(2.0) as usize;
    let mut previews = Vec::new();
    let mut members = Vec::new();
    let mut lines = Vec::new();
    let mut err = None;
    let t0 = Instant::now();
    let limit = Duration::from_secs(opt.max_secs);
    let cancel = || t0.elapsed() > limit || cancelled();
    let mut rng = crate::mutagen::Rng::new(seed);
    let cfg = crate::mutagen::MutationConfig::default();
    let mut on_member = |i: usize, m: &crate::mutagen::Member| {
        let label = crate::mutagen::TREE[i - 1].0;
        let p = dir.join(format!("{label}.m3p"));
        if let Err(e) = std::fs::write(&p, crate::m3p::write(&m.scene)) {
            err = Some(format!("{}: {e}", p.display()));
        }
        let img = crate::mutagen::preview(&m.scene, size, ph, false, threads)
            .map(|(rgb, w, h)| if (w, h) == (size, ph) { rgb } else { vec![0; size * ph * 3] })
            .unwrap_or_else(|_| vec![0; size * ph * 3]);
        let _ = crate::png::write_rgb(&p.with_extension("png").to_string_lossy(), size, ph, &img);
        members.push(obj([("n", Value::Num(i as f64)), ("file", s(p.display().to_string()))]));
        previews.push(img);
        lines.push(format!("{i:2}. {} — {}", p.display(), crate::mutagen::caption(&m.scene)));
    };
    crate::mutagen::generation(&cfg, &sc, &mut rng, threads, &mut on_member, &cancel)?;
    if let Some(e) = err {
        return Err(e);
    }
    let (sheet, sw, sh) = crate::mutagen::contact_sheet(&previews, size, ph);
    let _ = crate::png::write_rgb(&dir.join("sheet.png").to_string_lossy(), sw, sh, &sheet);
    let t = format!(
        "15 variations (seed {seed}) in {:.0} s, numbered left to right, top to bottom on the sheet:\n{}",
        t0.elapsed().as_secs_f64(),
        lines.join("\n")
    );
    let meta = panel_meta(vec![("kind", s("variations")), ("source", s(file)), ("members", Value::Arr(members))]);
    Ok((vec![text(&t), image(&sheet, sw, sh)], meta))
}

// ---------------------------------------------------------------------------
// the connection to the assistants

/// Where Claude's desktop app keeps its settings, on this system.
fn claude_desktop_config() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
    let dir = if cfg!(windows) {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        let roaming = std::env::var_os("APPDATA").map(PathBuf::from);
        claude_desktop_dir_windows(local.as_deref(), roaming.as_deref())
    } else if cfg!(target_os = "macos") {
        home.map(|h| h.join("Library/Application Support/Claude"))
    } else {
        // (no official Linux app: the builds of others keep it here)
        let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| home.map(|h| h.join(".config")));
        base.map(|b| b.join("Claude"))
    };
    dir.map(|d| d.join("claude_desktop_config.json"))
}

/// The settings folder of Claude's desktop app on Windows, which moved with
/// its installers (a user's 0.3.14 said "Not installed" beside the
/// installed app). The newest place that is there wins:
///
/// 1. `%LOCALAPPDATA%\Claude-Data\<package>`: the Store-style package
///    (claude.ai/download since 2026, seen with 5.11492.5:
///    `Claude-Data\claude_pzs8sxrjxfjjc`);
/// 2. `%LOCALAPPDATA%\Packages\Claude_*\LocalCache\Roaming\Claude`: where
///    Windows kept an earlier package's `%APPDATA%\Claude`. A package that
///    moved on to 1. leaves the folder behind with a `.user-data-left...`
///    note in it: not that one;
/// 3. `%APPDATA%\Claude`: the installer before the package.
///
/// With none there, 3. is the answer (its name is what the "not installed"
/// message shows).
fn claude_desktop_dir_windows(local: Option<&Path>, roaming: Option<&Path>) -> Option<PathBuf> {
    // (several folders in one place: the one whose settings were written
    // last, a folder with settings before one without)
    let newest = |dirs: Vec<PathBuf>| {
        dirs.into_iter().max_by_key(|d| {
            let cfg = d.join("claude_desktop_config.json");
            let m = std::fs::metadata(&cfg).or_else(|_| std::fs::metadata(d)).and_then(|m| m.modified()).ok();
            (cfg.is_file(), m)
        })
    };
    let subdirs = |d: PathBuf| -> Vec<PathBuf> { std::fs::read_dir(d).map(|r| r.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()).unwrap_or_default() };
    if let Some(local) = local {
        if let Some(d) = newest(subdirs(local.join("Claude-Data"))) {
            return Some(d);
        }
        let left = |d: &Path| std::fs::read_dir(d).is_ok_and(|r| r.flatten().any(|e| e.file_name().to_string_lossy().starts_with(".user-data-left")));
        let packages = subdirs(local.join("Packages"))
            .into_iter()
            .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("Claude_")))
            .map(|p| p.join("LocalCache").join("Roaming").join("Claude"))
            .filter(|d| d.is_dir() && !left(d))
            .collect();
        if let Some(d) = newest(packages) {
            return Some(d);
        }
    }
    roaming.map(|r| r.join("Claude"))
}

/// The command line program `mb3d` (the one assistants start): this
/// program, or the `mb3d` next to it (from the desktop program).
pub fn cli_program() -> Result<PathBuf, String> {
    let p = std::env::current_exe().map_err(|e| format!("cannot tell where this program is: {e}"))?;
    // (without Windows' `\\?\`: the path goes into Claude's settings and
    // into the command the user runs)
    let p = crate::appdirs::plain(std::fs::canonicalize(&p).unwrap_or(p));
    let is_cli = p.file_stem().is_some_and(|s| s == "mb3d");
    if is_cli {
        return Ok(p);
    }
    let sibling = p.with_file_name(if cfg!(windows) { "mb3d.exe" } else { "mb3d" });
    if sibling.is_file() {
        Ok(sibling)
    } else {
        Err(format!("the command line program {} is missing next to this one", sibling.display()))
    }
}

/// Whether Claude's desktop app is installed (its settings folder is
/// there) and whether mb3d is in its settings.
pub fn claude_desktop_status() -> (bool, bool) {
    let Some(cfg) = claude_desktop_config() else { return (false, false) };
    let installed = cfg.parent().is_some_and(Path::is_dir);
    let connected = std::fs::read_to_string(&cfg).ok().and_then(|t| json::parse(&t).ok()).is_some_and(|v| v.get("mcpServers").and_then(|m| m.get("mb3d")).is_some());
    (installed, connected)
}

/// Whether Claude Code is installed (`claude` on the PATH or in the native
/// installer's place; on Linux also its folder in the home folder) and
/// whether mb3d is among its servers for the user.
pub fn claude_code_status() -> (bool, bool) {
    // (Windows: %USERPROFILE%, where Claude Code keeps .claude.json;
    // HOME is set there only inside Git Bash)
    let home = if cfg!(windows) { std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) } else { std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) }.map(PathBuf::from);
    let on_path = std::env::var_os("PATH").is_some_and(|p| {
        std::env::split_paths(&p).any(|d| d.join("claude").is_file() || d.join("claude.exe").is_file() || d.join("claude.cmd").is_file())
    });
    // the native installer's place (on Windows not always on the PATH,
    // and not on this program's when it was started before the install)
    let native = home.as_ref().is_some_and(|h| h.join(".local").join("bin").join(if cfg!(windows) { "claude.exe" } else { "claude" }).is_file());
    // (the `.claude` folder tells only on Linux: on Windows and macOS
    // Claude's desktop app makes one too, at sign-in, with no `claude`
    // command anywhere)
    let installed = on_path || native || (cfg!(target_os = "linux") && home.as_ref().is_some_and(|h| h.join(".claude").is_dir()));
    // (CLAUDE_CONFIG_DIR moves .claude.json, as Claude Code reads it)
    let config_dir = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).or(home);
    let connected = config_dir
        .and_then(|h| std::fs::read_to_string(h.join(".claude.json")).ok())
        .and_then(|t| json::parse(&t).ok())
        .is_some_and(|v| v.get("mcpServers").and_then(|m| m.get("mb3d")).is_some());
    (installed, connected)
}

/// The `mcpServers` entry for this program.
fn entry(exe: &Path) -> Value {
    obj([("command", s(exe.to_string_lossy())), ("args", Value::Arr(vec![s("mcp")]))])
}

/// Adds (or with `remove` takes out) mb3d in Claude's desktop app's
/// settings, keeping everything else; a copy of the old file is kept next
/// to it.
pub fn claude_desktop(remove: bool, exe: &Path) -> Result<String, String> {
    let cfg = claude_desktop_config().ok_or("cannot find the settings folder of Claude's desktop app")?;
    let dir = cfg.parent().ok_or("bad settings path")?;
    if !dir.is_dir() {
        return Err(format!("Claude's desktop app does not seem to be installed ({} is missing). Install it from claude.ai/download, start it once, then run this again.", dir.display()));
    }
    let old = std::fs::read_to_string(&cfg).unwrap_or_default();
    let mut v = if old.trim().is_empty() { Value::Obj(Vec::new()) } else { json::parse(&old).map_err(|e| format!("{} is not valid JSON ({e}); it was left as it is", cfg.display()))? };
    let Value::Obj(top) = &mut v else { return Err(format!("{} does not hold a JSON object; it was left as it is", cfg.display())) };
    if !top.iter().any(|(k, _)| k == "mcpServers") {
        top.push(("mcpServers".into(), Value::Obj(Vec::new())));
    }
    let servers = top.iter_mut().find(|(k, _)| k == "mcpServers").map(|(_, v)| v).ok_or("mcpServers")?;
    let Value::Obj(list) = servers else { return Err("mcpServers is not an object; the file was left as it is".into()) };
    list.retain(|(k, _)| k != "mb3d");
    if !remove {
        list.push(("mb3d".into(), entry(exe)));
    }
    if !old.is_empty() {
        let backup = cfg.with_extension("json.before-mb3d");
        std::fs::write(&backup, &old).map_err(|e| format!("{}: {e}", backup.display()))?;
    }
    std::fs::write(&cfg, json::pretty(&v)).map_err(|e| format!("{}: {e}", cfg.display()))?;
    crate::log::info("mcp", &format!("{} mb3d in {}", if remove { "removed" } else { "added" }, cfg.display()));
    Ok(if remove {
        format!("mb3d was taken out of Claude's desktop app ({}). Restart the app.", cfg.display())
    } else {
        format!("mb3d was added to Claude's desktop app ({}). Quit the app completely and start it again; then ask it for example: \"What did I render last in mb3d?\"", cfg.display())
    })
}

/// The command that adds mb3d to Claude Code (for the user to run: this
/// program starts no other programs).
///
/// One line that runs alike in PowerShell, Command Prompt, Git Bash and
/// the terminals of Linux and macOS: the options before the name and no
/// `--` (PowerShell takes `--` as its own end of options when Claude Code
/// was installed through npm, a PowerShell script, and mb3d's one argument
/// `mcp` needs none); the program in double quotes on Windows always (its
/// paths often hold spaces; Command Prompt and PowerShell both take them),
/// elsewhere when it has a space.
pub fn claude_code_command(remove: bool, exe: &Path) -> Result<String, String> {
    Ok(if remove { "claude mcp remove --scope user mb3d".to_string() } else { format!("claude mcp add --scope user mb3d {} mcp", quote_program(&exe.to_string_lossy(), cfg!(windows))) })
}

fn quote_program(t: &str, windows: bool) -> String {
    if windows || t.contains(' ') { format!("\"{t}\"") } else { t.to_string() }
}

/// How to install Claude Code (from its documentation): PowerShell's line
/// on Windows, the shell script elsewhere.
pub fn claude_code_install() -> &'static str {
    if cfg!(windows) { "irm https://claude.ai/install.ps1 | iex" } else { "curl -fsSL https://claude.ai/install.sh | bash" }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(opt: &Options, line: &str) -> Value {
        handle(opt, &json::parse(line).unwrap()).unwrap()
    }

    /// The line runs alike in every shell: no `--`, the program quoted on
    /// Windows (a user ran 0.3.13's in Windows' Run box; PowerShell may
    /// take `--` as its own).
    /// Claude's desktop app on Windows: the package's `Claude-Data` folder
    /// before the folder an earlier package left, before `%APPDATA%`
    /// (0.3.14 looked only there and said "Not installed").
    #[test]
    fn claudes_windows_settings_folder_follows_its_installers() {
        let root = std::env::temp_dir().join(format!("mb3d-mcp-claude-dirs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (local, roaming) = (root.join("Local"), root.join("Roaming"));
        let find = || claude_desktop_dir_windows(Some(&local), Some(&roaming));
        // nothing installed: the old place (named in the message)
        std::fs::create_dir_all(&local).unwrap();
        assert_eq!(find(), Some(roaming.join("Claude")));
        // the installer before the package
        std::fs::create_dir_all(roaming.join("Claude")).unwrap();
        assert_eq!(find(), Some(roaming.join("Claude")));
        // an earlier package: Windows' own copy of %APPDATA%\Claude
        let pkg = local.join("Packages").join("Claude_pzs8sxrjxfjjc").join("LocalCache").join("Roaming").join("Claude");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::create_dir_all(local.join("Packages").join("Microsoft.Other_8wekyb").join("LocalCache").join("Roaming").join("Claude")).unwrap();
        assert_eq!(find(), Some(pkg.clone()));
        // ... which the package of today left behind with a note
        std::fs::write(pkg.join(".user-data-left.claude_pzs8sxrjxfjjc"), "{}").unwrap();
        assert_eq!(find(), Some(roaming.join("Claude")));
        // the package of today (as on a fresh Windows 11 with 5.11492.5)
        let data = local.join("Claude-Data").join("claude_pzs8sxrjxfjjc");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(local.join("Claude-Data").join("README.txt"), "").unwrap();
        assert_eq!(find(), Some(data.clone()));
        // two packages: the one with settings
        let other = local.join("Claude-Data").join("claude_other");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(data.join("claude_desktop_config.json"), "{}").unwrap();
        assert_eq!(find(), Some(data));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn claude_codes_command_has_no_double_dash_and_quotes_windows_paths() {
        let c = claude_code_command(false, Path::new("/opt/mb3d/mb3d")).unwrap();
        assert!(!c.contains(" -- "), "{c}");
        assert!(c.starts_with("claude mcp add --scope user mb3d ") && c.ends_with(" mcp"), "{c}");
        assert_eq!(quote_program(r"C:\mb3d\mb3d.exe", true), r#""C:\mb3d\mb3d.exe""#);
        assert_eq!(quote_program("/home/a b/mb3d", false), "\"/home/a b/mb3d\"");
        assert_eq!(quote_program("/opt/mb3d", false), "/opt/mb3d");
        assert_eq!(claude_code_command(true, Path::new("x")).unwrap(), "claude mcp remove --scope user mb3d");
    }

    #[test]
    fn the_handshake_and_the_tools() {
        let opt = Options { output: std::env::temp_dir().join(format!("mb3d-mcp-test-{}", std::process::id())), ..Options::default() };
        let r = ask(&opt, r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#);
        let res = r.get("result").unwrap();
        assert_eq!(res.get("protocolVersion").and_then(Value::as_str), Some("2025-03-26"));
        assert!(handle(&opt, &json::parse(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).unwrap()).is_none());
        let list = ask(&opt, r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#);
        let Some(Value::Arr(tools)) = list.get("result").and_then(|r| r.get("tools")) else { panic!() };
        assert_eq!(tools.len(), 19);
        // the tools with pictures name the view, and the view is there
        let view = |t: &Value| t.get("_meta").and_then(|m| m.get("ui")).and_then(|u| u.get("resourceUri")).and_then(Value::as_str).map(String::from);
        let with: Vec<&str> = tools.iter().filter(|t| view(t).is_some()).filter_map(|t| t.get("name").and_then(Value::as_str)).collect();
        assert_eq!(with, ["render", "variations", "preview_folder", "window", "adjust", "window_state", "thumbnail", "custom_formula", "import_map", "export_3d", "batch"]);
        // the panel's own tools are hidden from the assistant
        let app_only: Vec<&str> = tools
            .iter()
            .filter(|t| t.get("_meta").and_then(|m| m.get("ui")).and_then(|u| u.get("visibility")).is_some_and(|v| v.to_json() == r#"["app"]"#))
            .filter_map(|t| t.get("name").and_then(Value::as_str))
            .collect();
        assert_eq!(app_only, ["adjust", "window_state", "thumbnail"]);
        assert!(tools.iter().filter_map(view).all(|u| u == VIEW_URI));
        let read = ask(&opt, r#"{"jsonrpc":"2.0","id":5,"method":"resources/read","params":{"uri":"ui://mb3d/picture.html"}}"#);
        let Some(Value::Arr(contents)) = read.get("result").and_then(|r| r.get("contents")) else { panic!("{}", read.to_json()) };
        assert_eq!(contents[0].get("mimeType").and_then(Value::as_str), Some(VIEW_MIME));
        let html = contents[0].get("text").and_then(Value::as_str).unwrap();
        assert!(html.starts_with("<!DOCTYPE html>") && html.contains("ui/notifications/tool-result"));
        let listed = ask(&opt, r#"{"jsonrpc":"2.0","id":6,"method":"resources/list"}"#);
        assert!(listed.to_json().contains(VIEW_URI));
        let unknown = ask(&opt, r#"{"jsonrpc":"2.0","id":7,"method":"resources/read","params":{"uri":"ui://mb3d/nope"}}"#);
        assert!(unknown.get("error").is_some());
        let bad = ask(&opt, r#"{"jsonrpc":"2.0","id":3,"method":"nope"}"#);
        assert_eq!(bad.get("error").and_then(|e| e.get("code")).and_then(Value::as_f64), Some(-32601.0));
        let missing = ask(&opt, r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"render","arguments":{"file":"/nonexistent.m3p"}}}"#);
        assert_eq!(missing.get("result").and_then(|r| r.get("isError")).and_then(Value::as_bool), Some(true));
    }

    #[test]
    fn cancels_and_answers_are_taken_beside_the_work() {
        let p = |t: &str| json::parse(t).unwrap();
        // a call cancelled before it started gets no answer and is not run
        assert!(routed(&p(r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":"never-run-77"}}"#)));
        let opt = Options::default();
        assert!(handle(&opt, &p(r#"{"jsonrpc":"2.0","id":"never-run-77","method":"tools/call","params":{"name":"scene_guide","arguments":{}}}"#)).is_none());
        // (once: the same id again is answered)
        assert!(handle(&opt, &p(r#"{"jsonrpc":"2.0","id":"never-run-77","method":"tools/call","params":{"name":"scene_guide","arguments":{}}}"#)).is_some());
        // an answer to a question of ours is kept for the one who asked
        assert!(routed(&p(r#"{"jsonrpc":"2.0","id":"mb3d-ask-test","result":{"action":"accept"}}"#)));
        assert!(session().answers.iter().any(|(i, _)| i == "mb3d-ask-test"));
        // requests are not taken away
        assert!(!routed(&p(r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#)));
        assert!(!routed(&p(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)));
        // an app that cannot ask: the assistant is to ask
        assert_eq!(agreed(&p(r#"{"confirm_large":true}"#), "x"), Ok(true));
    }

    #[test]
    fn the_guide_changes_one_light_or_formula_in_place() {
        // what the guide tells works as it says
        assert!(GUIDE.contains("[light N]") && GUIDE.contains("remove_formula = N") && !GUIDE.contains("Use this for anything in"));
        let sc = Scene::default().apply("[light 1]\ncolor = #FFB868\n[light 2]\non = true\namplitude = 1.4").unwrap();
        let sc = sc.apply("[light 2]\ncolor = #A8C8FF").unwrap();
        let t = sc.to_text();
        assert!(t.contains("#FFB868") && t.contains("#A8C8FF"), "{t}");
        let two = sc.apply("[formula 2]\nname = Amazing Box").unwrap();
        assert_eq!(two.formulas.len(), 2);
        assert_eq!(two.apply("remove_formula = 2").unwrap().formulas.len(), 1);
    }

    #[test]
    fn view_angles_give_back_the_view_and_whole_scenes_change() {
        let mut sc = Scene::preset("Integer Power").unwrap();
        sc = sc.apply("rotation = -40, 30, 10").unwrap();
        let a = view_angles(&sc).expect("angles that rebuild the view");
        let again = sc.clone().apply(&format!("rotation = {}, {}, {}", a[0], a[1], a[2])).unwrap();
        let (n1, n2) = (crate::math::normalise_matrix_to(1.0, &sc.vgrads), crate::math::normalise_matrix_to(1.0, &again.vgrads));
        assert!((0..3).all(|i| (0..3).all(|j| (n1[i][j] - n2[i][j]).abs() < 1e-6)));
        // a whole edited scene keeps its two lights
        let dir = std::env::temp_dir().join(format!("mb3d-mcp-scene-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("t.m3s");
        let mut base = Scene::preset("Integer Power").unwrap().to_text();
        base.push_str("\n[light]\ncolor = #123456\n[light]\ncolor = #4060A0\n");
        std::fs::write(&f, &base).unwrap();
        let edited = base.replacen("color = #123456", "color = #FFB868", 1);
        let opt = Options { output: dir.join("AI"), ..Options::default() };
        let args = obj([("file", s(f.to_string_lossy())), ("scene", s(edited)), ("name", s("warm"))]);
        call(&opt, "change_scene", &args).unwrap();
        let (warm, _) = load(&dir.join("AI/warm.m3p").to_string_lossy()).unwrap();
        let on: Vec<_> = warm.lighting.lights.iter().filter(|l| l.on).collect();
        assert_eq!(on.len(), base.matches("[light]").count(), "every light stays on");
        assert!(on.iter().any(|l| l.color == [0xFF, 0xB8, 0x68]), "the edited colour: {:?}", on.iter().map(|l| l.color).collect::<Vec<_>>());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn too_large_needs_the_users_agreement() {
        let dir = std::env::temp_dir().join(format!("mb3d-mcp-big-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("t.m3s");
        std::fs::write(&f, Scene::preset("Integer Power").unwrap().to_text()).unwrap();
        let opt = Options { output: dir.join("AI"), max_pixels: 100 * 100, max_secs: 60 };
        let args = json::parse(&format!(r#"{{"file":{},"width":400}}"#, s(f.to_string_lossy()).to_json())).unwrap();
        let e = call(&opt, "render", &args).unwrap_err();
        assert!(e.contains("confirm_large"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_panel_gets_its_extras_beside_unchanged_answers() {
        let dir = std::env::temp_dir().join(format!("mb3d-mcp-panel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("box.m3s");
        let mut sc = Scene::preset("Amazing Box").unwrap();
        sc.width = 64;
        sc.height = 48;
        std::fs::write(&f, sc.to_text()).unwrap();
        let opt = Options { output: dir.join("AI"), ..Options::default() };
        let q = |t: &str| s(t).to_json();
        let tool = |name: &str, args: String| {
            ask(&opt, &format!(r#"{{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{{"name":"{name}","arguments":{args}}}}}"#))
                .get("result")
                .cloned()
                .unwrap()
        };
        let kinds = |r: &Value| match r.get("content") {
            Some(Value::Arr(c)) => c.iter().filter_map(|i| i.get("type").and_then(Value::as_str).map(String::from)).collect::<Vec<_>>(),
            _ => Vec::new(),
        };
        // render: what the assistant gets is as before (a text, a picture);
        // the panel's file and slider values ride in _meta
        let r = tool("render", format!(r#"{{"file":{}}}"#, q(&f.to_string_lossy())));
        assert_eq!(kinds(&r), ["text", "image"], "{}", r.to_json());
        assert_eq!(r.get("isError").and_then(Value::as_bool), Some(false));
        let m = r.get("_meta").and_then(|m| m.get("mb3d")).unwrap();
        assert_eq!(m.get("kind").and_then(Value::as_str), Some("picture"));
        assert_eq!(m.get("file").and_then(Value::as_str), Some(f.to_string_lossy().as_ref()));
        let zoom = m.get("controls").and_then(|c| c.get("zoom")).and_then(Value::as_f64).unwrap();
        assert!((zoom - sc.zoom).abs() < 1e-9, "{zoom}");
        // a plain tool has no _meta
        let g = tool("scene_guide", "{}".into());
        assert!(g.get("_meta").is_none());
        // adjust: a copy in the output folder with the values, the user's
        // file untouched; from the copy it writes over the copy
        let before = std::fs::read(&f).unwrap();
        let r = tool("adjust", format!(r#"{{"file":{},"depth_fog":40,"finish_warmth":0.5,"width":160}}"#, q(&f.to_string_lossy())));
        assert_eq!(kinds(&r), ["text", "image"], "{}", r.to_json());
        let copy = r.get("_meta").and_then(|m| m.get("mb3d")).and_then(|m| m.get("file")).and_then(Value::as_str).unwrap().to_string();
        assert!(copy.ends_with("box tuned.m3p"), "{copy}");
        assert_eq!(std::fs::read(&f).unwrap(), before);
        let (tuned, _) = load(&copy).unwrap();
        let t = tuned.to_text();
        assert!(t.lines().any(|l| l.replace(' ', "") == "depth_fog=40"), "{t}");
        let r = tool("adjust", format!(r#"{{"file":{},"fly_x":0.5,"fly_y":0.5,"width":160}}"#, q(&copy)));
        let again = r.get("_meta").and_then(|m| m.get("mb3d")).and_then(|m| m.get("file")).and_then(Value::as_str).unwrap();
        assert_eq!(again, copy, "the panel's copy is written over");
        let (flown, _) = load(&copy).unwrap();
        assert!(flown.mid != tuned.mid || flown.zoom != tuned.zoom || flown.z_start != tuned.z_start, "the camera flew");
        let bad = tool("adjust", format!(r#"{{"file":{},"fly_x":3,"fly_y":0.5}}"#, q(&copy)));
        assert_eq!(bad.get("isError").and_then(Value::as_bool), Some(true));
        // variations: the sheet as before, the members for the grid in
        // _meta, each with its small picture for `thumbnail`
        let r = tool("variations", format!(r#"{{"file":{},"seed":7}}"#, q(&f.to_string_lossy())));
        assert_eq!(kinds(&r), ["text", "image"], "{}", r.to_json());
        let Some(Value::Arr(members)) = r.get("_meta").and_then(|m| m.get("mb3d")).and_then(|m| m.get("members")).cloned() else { panic!("{}", r.to_json()) };
        assert_eq!(members.len(), 15);
        let first = members[0].get("file").and_then(Value::as_str).unwrap().to_string();
        let r = tool("thumbnail", format!(r#"{{"file":{}}}"#, q(&first)));
        assert_eq!(kinds(&r), ["image"], "{}", r.to_json());
        // thumbnail reads nothing outside the output folder
        std::fs::write(dir.join("box.png"), b"x").unwrap();
        let r = tool("thumbnail", format!(r#"{{"file":{}}}"#, q(&f.to_string_lossy())));
        assert_eq!(r.get("isError").and_then(Value::as_bool), Some(true));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
