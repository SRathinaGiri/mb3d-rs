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
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Keeps the private name of a running MCP executable. On Windows the file is
/// removed when possible; if the image is still locked, the next MCP start
/// removes it after this process has gone.
pub struct ReplaceableExecutable {
    #[cfg(windows)]
    running: Option<std::path::PathBuf>,
}

impl Drop for ReplaceableExecutable {
    fn drop(&mut self) {
        #[cfg(windows)]
        if let Some(path) = self.running.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// On Windows, lets an installed `mb3d.exe mcp` be replaced while the MCP
/// server is running. Windows permits a mapped executable to be renamed but
/// not overwritten: move this process's image to a private sibling and put an
/// identical, unused file back at the configured path. New assistant
/// connections and an update both continue to find `mb3d.exe` there.
///
/// Elsewhere, and for commands other than the long-lived MCP server, this is
/// a no-op.
pub fn replaceable_executable(enable: bool) -> ReplaceableExecutable {
    #[cfg(windows)]
    {
        let running = enable.then(make_executable_replaceable).flatten();
        ReplaceableExecutable { running }
    }
    #[cfg(not(windows))]
    {
        let _ = enable;
        ReplaceableExecutable {}
    }
}

#[cfg(windows)]
fn make_executable_replaceable() -> Option<std::path::PathBuf> {
    let original = std::env::current_exe().ok().and_then(|p| std::fs::canonicalize(p).ok())?;
    make_path_replaceable(&original, std::process::id())
}

#[cfg(windows)]
fn make_path_replaceable(original: &std::path::Path, pid: u32) -> Option<std::path::PathBuf> {
    let dir = original.parent()?;
    let stem = original.file_stem()?.to_string_lossy();
    let prefix = format!(".{stem}-mcp-running-");
    // A running image cannot be removed. Dead images left by a forced stop can
    // and do go here, without a process list or a stale-PID assumption.
    if let Ok(files) = std::fs::read_dir(dir) {
        for file in files.flatten() {
            let name = file.file_name();
            let name = name.to_string_lossy();
            if name.starts_with(&prefix) && name.ends_with(".exe") {
                let _ = std::fs::remove_file(file.path());
            }
        }
    }
    let running = dir.join(format!("{prefix}{pid}.exe"));
    let staged = dir.join(format!(".{stem}-mcp-stage-{pid}.exe"));
    let _ = std::fs::remove_file(&staged);
    std::fs::copy(original, &staged).ok()?;
    if std::fs::rename(original, &running).is_err() {
        let _ = std::fs::remove_file(&staged);
        return None;
    }
    if std::fs::rename(&staged, original).is_err() {
        // Best effort rollback: never deliberately leave the configured path
        // missing, even on a read-only folder or an over-eager virus scanner.
        let _ = std::fs::rename(&running, original);
        let _ = std::fs::remove_file(&staged);
        return None;
    }
    Some(running)
}

/// The protocol versions this side speaks (the newest first).
const PROTOCOLS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
/// The previews returned to the assistant: at most this wide or high.
const THUMB: usize = 512;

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
lately in the desktop program, recent_log what happened there; preview_folder shows the files \
of a folder; formula_help lists formulas and their settings. Pictures and files are written \
only into the output folder named in the answers. Renders above the size limit need the user's \
agreement: ask, then pass confirm_large: true.";

/// What the keys of a scene do, for an assistant turning wishes into
/// settings (the `scene_guide` tool).
pub(crate) const GUIDE: &str = "\
How to change a scene (mb3d scene text, as describe_scene shows it)

Two ways with change_scene:
- `changes`: `key = value` lines of GLOBAL keys only (the lines before the first [formula] or
  [light] section). Everything else stays.
- `scene`: the WHOLE scene text from describe_scene with your edits. Use this for anything in
  [formula] or [light] sections: in `changes` a [light] section switches off every light not
  listed, and a [formula] section adds a formula instead of changing one.

Lights ([light] sections, up to 6; `slot` keeps MB3D's numbering)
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
Two objects (not in MB3D): with de_combination (min = union, max = intersection, ...), the
  second hybrid part placed apart: part2_position = x, y, z; part2_rotation = degrees x, y, z;
  part2_scale (1 = as is).
HDR lighting: background_image = a .hdr picture (with background_direct = false) lights a
  montecarlo render; its sun becomes a light with soft shadows.
Formulas ([formula] sections, up to 6, an alternating hybrid)
- name, iterations, and the formula's own values (formula_help NAME lists them). Small changes
  of a formula value can change the shape a lot; preview after each.

Work in small steps: change, preview, look, adjust.";

/// Serves requests until the input ends.
pub fn serve(opt: Options) -> Result<(), String> {
    crate::log::info("mcp", &format!("MCP mode started; output folder {}", opt.output.display()));
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line.map_err(|e| format!("standard input: {e}"))?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match json::parse(&line) {
            Ok(req) => handle(&opt, &req),
            Err(e) => Some(error_reply(Value::Null, -32700, &format!("parse error: {e}"))),
        };
        if let Some(r) = reply {
            writeln!(out, "{}", r.to_json()).map_err(|e| format!("standard output: {e}"))?;
            out.flush().map_err(|e| format!("standard output: {e}"))?;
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
            let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOLS[0]);
            let version = if PROTOCOLS.contains(&asked) { asked } else { PROTOCOLS[0] };
            result_reply(
                id,
                obj([
                    ("protocolVersion", s(version)),
                    ("capabilities", obj([("tools", obj([("listChanged", Value::Bool(false))]))])),
                    ("serverInfo", obj([("name", s("mb3d")), ("title", s("Mandelbulb3D (mb3d-rs)")), ("version", s(env!("CARGO_PKG_VERSION")))])),
                    ("instructions", s(INSTRUCTIONS)),
                ]),
            )
        }
        "ping" => result_reply(id, Value::Obj(Vec::new())),
        "tools/list" => result_reply(id, obj([("tools", tools())])),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            let args = params.get("arguments").cloned().unwrap_or(Value::Obj(Vec::new()));
            crate::log::info("mcp", &format!("tool {name} {}", args.to_json()));
            let t0 = Instant::now();
            let r = call(opt, &name, &args);
            let secs = t0.elapsed().as_secs_f64();
            let (content, is_error) = match r {
                Ok(c) => {
                    crate::log::info("mcp", &format!("tool {name} done in {secs:.1} s"));
                    (c, false)
                }
                Err(e) => {
                    crate::log::warn("mcp", &format!("tool {name}: {e}"));
                    (vec![text(&e)], true)
                }
            };
            result_reply(id, obj([("content", Value::Arr(content)), ("isError", Value::Bool(is_error))]))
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

fn tools() -> Value {
    Value::Arr(vec![
        tool(
            "describe_scene",
            "Describe a parameter file",
            "The settings of a Mandelbulb3D parameter file (.m3p, .m3i or text parameters) as `key = value` lines: size, camera, formulas and their values, lights, colours, quality. Use the same keys with change_scene.",
            schema(&[("file", "string", "the parameter file (a full path)")], &["file"]),
        ),
        tool(
            "change_scene",
            "Change settings and save a copy",
            "Writes a copy of a parameter file with changes (the file itself stays as it is): `changes` are `key = value` lines of global keys; or `scene` is the whole scene text from describe_scene, edited (needed for lights and formulas; see scene_guide). The copy goes into the output folder; its path and the changed lines are in the answer.",
            schema(
                &[
                    ("file", "string", "the parameter file to start from"),
                    ("changes", "string", "`key = value` lines of global keys"),
                    ("scene", "string", "the whole edited scene text (instead of changes)"),
                    ("name", "string", "a name for the copy (without extension); optional"),
                ],
                &["file"],
            ),
        ),
        tool(
            "render",
            "Render a picture",
            "Calculates the picture of a parameter file (with its shadows, ambient occlusion and other effects) and saves it as PNG in the output folder; the answer shows it (at most 512 pixels). `preview: true` renders a quick small one (640 wide) to judge a change. Without width/height the file's own size is used. Above the size limit (4K by default) ask the user first and pass `confirm_large: true`.",
            schema(
                &[
                    ("file", "string", "the parameter file"),
                    ("preview", "boolean", "a quick small picture"),
                    ("width", "number", "picture width in pixels (keeps the proportions unless height is given too)"),
                    ("height", "number", "picture height in pixels"),
                    ("name", "string", "a name for the PNG (without extension); optional"),
                    ("confirm_large", "boolean", "the user agreed to a picture above the size limit"),
                ],
                &["file"],
            ),
        ),
        tool(
            "variations",
            "Make random variations",
            "Breeds 15 random variations of a parameter file (Mandelbulb3D's MutaGen: other formulas, values, iterations) and shows them on one sheet. Each is saved as a parameter file in a folder in the output folder; render one of them to see it large.",
            schema(&[("file", "string", "the parameter file"), ("seed", "number", "a number for repeatable variations; optional")], &["file"]),
        ),
        tool(
            "scene_guide",
            "How to change scene settings",
            "Which scene keys do what (light colours and strength, fog, background, camera, detail, effects, formulas) and how to change lights and formulas safely. Read it once before using change_scene.",
            schema(&[], &[]),
        ),
        tool(
            "formula_help",
            "Formulas and their settings",
            "Without a name: the names of all formulas (built-in and from the formula folder). With a name: that formula's settings and their default values.",
            schema(&[("name", "string", "a formula name; optional")], &[]),
        ),
        tool(
            "preview_folder",
            "Preview the files of a folder",
            "Small previews of the parameter files in a folder (up to 24, newest first) on one numbered sheet, with the list of files.",
            schema(&[("folder", "string", "the folder (a full path)"), ("count", "number", "how many (default 12, at most 24)")], &["folder"]),
        ),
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
                    ("kind", "string", "only one kind: ui, calc, message, file, window, console, session, mcp; optional"),
                ],
                &[],
            ),
        ),
    ])
}

fn arg_str<'a>(a: &'a Value, k: &str) -> Option<&'a str> {
    a.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty())
}

fn arg_num(a: &Value, k: &str) -> Option<f64> {
    a.get(k).and_then(Value::as_f64).filter(|v| v.is_finite())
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
        "scene_guide" => Ok(vec![text(GUIDE)]),
        "formula_help" => formula_help(a),
        "preview_folder" => preview_folder(opt, a),
        "variations" => variations(opt, a),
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
        _ => Err(format!("unknown tool {name}")),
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
    let (mut sc, _) = load(file)?;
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
    if (w * h) as u64 > opt.max_pixels && !a.get("confirm_large").and_then(Value::as_bool).unwrap_or(false) {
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
    std::fs::create_dir_all(&opt.output).map_err(|e| format!("{}: {e}", opt.output.display()))?;
    let t0 = Instant::now();
    let limit = Duration::from_secs(opt.max_secs);
    let cancel = || t0.elapsed() > limit;
    let (p, g) = crate::render::calculate_with(&sc, &|_, _| {}, &crate::render::no_stage, &cancel, 2, None, None)?;
    if cancel() {
        return Err(format!("stopped after the time limit of {} minutes set for assistants", opt.max_secs / 60));
    }
    let rgb = crate::render::paint(&sc, &p, &g);
    let secs = t0.elapsed().as_secs_f64();
    let (pw, ph) = (sc.width as usize, sc.height as usize);
    let default_stem = format!("{} {pw}x{ph}{}", stem_of(file), if preview { " preview" } else { "" });
    let stem = clean(arg_str(a, "name").unwrap_or(&default_stem));
    let path = free_path(&opt.output, &stem, "png");
    crate::png::write_rgb(&path.to_string_lossy(), pw, ph, &rgb).map_err(|e| format!("{}: {e}", path.display()))?;
    #[cfg(feature = "gpu")]
    let on = if crate::gpu::enabled() { format!(" ({})", crate::gpu::last_status()) } else { " (on the CPU)".to_string() };
    #[cfg(not(feature = "gpu"))]
    let on = " (on the CPU)".to_string();
    let t = format!("Rendered {pw} x {ph} in {secs:.1} s{on}; saved as {}", path.display());
    crate::log::info("mcp", &t);
    Ok(vec![text(&t), image(&rgb, pw, ph)])
}

fn variations(opt: &Options, a: &Value) -> Result<Vec<Value>, String> {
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
    let mut lines = Vec::new();
    let mut err = None;
    let t0 = Instant::now();
    let limit = Duration::from_secs(opt.max_secs);
    let cancel = || t0.elapsed() > limit;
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
    Ok(vec![text(&t), image(&sheet, sw, sh)])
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

    #[cfg(windows)]
    #[test]
    fn an_mcp_image_leaves_the_configured_executable_replaceable() {
        let dir = std::env::temp_dir().join(format!("mb3d-mcp-replace-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("mb3d.exe");
        std::fs::write(&exe, b"old program").unwrap();
        // What a forcibly stopped older MCP process can leave behind.
        let stale = dir.join(".mb3d-mcp-running-1.exe");
        std::fs::write(&stale, b"stale").unwrap();

        let running = make_path_replaceable(&exe, 42).expect("the executable was moved aside");
        assert_eq!(std::fs::read(&exe).unwrap(), b"old program");
        assert_eq!(std::fs::read(&running).unwrap(), b"old program");
        assert!(!stale.exists());
        // An update replaces the configured path without touching the image
        // from which the MCP server continues to run.
        std::fs::write(&exe, b"new program").unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new program");
        assert_eq!(std::fs::read(&running).unwrap(), b"old program");

        std::fs::remove_file(exe).unwrap();
        std::fs::remove_file(running).unwrap();
        std::fs::remove_dir(dir).unwrap();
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
        assert_eq!(tools.len(), 9);
        let bad = ask(&opt, r#"{"jsonrpc":"2.0","id":3,"method":"nope"}"#);
        assert_eq!(bad.get("error").and_then(|e| e.get("code")).and_then(Value::as_f64), Some(-32601.0));
        let missing = ask(&opt, r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"render","arguments":{"file":"/nonexistent.m3p"}}}"#);
        assert_eq!(missing.get("result").and_then(|r| r.get("isError")).and_then(Value::as_bool), Some(true));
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
}
