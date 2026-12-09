//! More tools for assistants (`mb3d mcp`): custom formulas, map pictures,
//! 3D export (BulbTracer2's mesh, voxel slices, a 16 bit depth map) and
//! batch rendering.  Part of `mcp.rs` (its helpers and limits).

use super::{arg_num, arg_str, clean, free_path, image, load, schema, stem_of, text, tool, with_view, worker_threads, Options};
use crate::json::Value;
use crate::scene::Scene;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A line in the description of formulas this tool wrote: such a file in
/// the program's formula folder may be replaced by a new version.
const MADE_HERE: &str = "Written with an AI assistant through mb3d.";

pub(super) fn tools() -> Vec<Value> {
    vec![
        with_view(tool(
            "custom_formula",
            "Write a new formula",
            "Writes a new fractal formula in the Pascal of Mandelbulb3D's JIT formulas (as its formula editor): one \
             `procedure Name(var x, y, z, w: Double; PIteration3D: TPIteration3D);` with `var` and `begin ... end;`, \
             changing x, y, z (and w) once per iteration; the constant of the iteration is PIteration3D^.J1, J2, J3 \
             (the point for Mandelbrot sets, the Julia values for Julia sets). Math: Sqrt, Sqr, Abs, Sin, Cos, SinCos, \
             ArcTan2, ArcSin, ArcCos, Power, Exp, Ln, Min, Max, Round, Trunc, if/while/for/case. The formula's \
             settings are options: lines like `Double Exponent = 8` or `Integer Folds = 2`, used as variables by their \
             name (without spaces) in the code; an option must not be named like a math function (not Power, Sin, ...). mb3d checks that it compiles, saves it into the output folder's \
             Formulas folder (a new version replaces the one before) and renders a test picture: the scene `file` \
             with its first formula replaced, or a plain scene. Use it afterwards in change_scene with \
             `[formula 1]` `name = <name>`. install: true also copies it into the desktop program's formula folder, \
             so the user can pick it there (never over another formula). Look at formula_help for the names that \
             exist; a JIT formula's file in the formula folder shows more examples.",
            schema(
                &[
                    ("name", "string", "the formula's name: letters, digits, _ and -; not a name that exists"),
                    ("code", "string", "the procedure (Pascal), or a whole .m3f file with [OPTIONS], [SOURCE] and [END]"),
                    ("options", "string", "the settings, one per line: `Double Exponent = 8`, `Integer Steps = 3` (type, name, default; not a math function's name)"),
                    ("description", "string", "what it does, for the formula's help text; optional"),
                    ("file", "string", "a scene to test it in (its first formula is replaced); optional"),
                    ("install", "boolean", "also copy it into the desktop program's formula folder"),
                ],
                &["name", "code"],
            ),
        )),
        with_view(tool(
            "import_map",
            "Make a picture a map",
            "Makes a picture of the user's (PNG, JPG, BMP, a full path) a numbered map of mb3d, copied into the \
             program's map folder (never over a file; a picture that is a map already keeps its number). Maps are \
             used by number: height-map formulas (e.g. HeightMapIFS, SphereHeightMap, CylinderHeightMap: their \
             `Map nr` option), `diffuse_map = N` (the picture as the surface's colour), `map = N` in a [light N] \
             section (a light map). Shows the picture.",
            schema(&[("picture", "string", "the picture file (a full path; ~ or %USERPROFILE% for the home folder)")], &["picture"]),
        )),
        with_view(tool(
            "export_3d",
            "Export the object in 3D",
            "Exports the fractal object of a scene for 3D programs and printing: kind `mesh` (a triangle mesh as \
             Mandelbulb3D's BulbTracer2 makes it: OBJ, PLY or STL; resolution = grid steps per side, default 256), \
             `voxels` (a stack of black and white slice pictures, `slices` of them, default 256) or `depth` (a 16 \
             bit depth picture of the view, near = bright, usable as a height map: import it with import_map). \
             Written into the output folder; the answer shows a picture of the result. Meshes above resolution 512 \
             and more than 512 slices take long and need confirm_large.",
            schema(
                &[
                    ("file", "string", "the parameter file, or `window`"),
                    ("kind", "string", "mesh, voxels or depth"),
                    ("format", "string", "mesh: obj (default), ply or stl"),
                    ("resolution", "number", "mesh: grid steps per side (32 to 1024, default 256)"),
                    ("colors", "boolean", "mesh: the surface's colours from the palette (OBJ and PLY)"),
                    ("smooth", "number", "mesh: smoothing passes afterwards (0 to 50, default 0)"),
                    ("sharpness", "number", "mesh: surface sharpness (default 0.5; higher follows finer detail)"),
                    ("scale", "number", "mesh: the size of the traced cube (default 0.5: the view's width)"),
                    ("slices", "number", "voxels: how many slices (16 to 2048, default 256)"),
                    ("width", "number", "depth: the picture's width (default the scene's)"),
                    ("name", "string", "the file name to use; optional"),
                    ("confirm_large", "boolean", "the user agreed to a long export"),
                ],
                &["file", "kind"],
            ),
        )),
        with_view(tool(
            "batch",
            "Render many files",
            "Renders several parameter files one after another (as Mandelbulb3D's batch list): `files` (a list of \
             full paths) or every parameter file of a `folder`, each with the same `changes` (key = value lines; \
             optional), saved as PNG into one folder of the output folder. The answer shows all of them numbered on \
             one sheet.",
            schema(
                &[
                    ("files", "array", "the parameter files (full paths)"),
                    ("folder", "string", "or: a folder whose parameter files are rendered (newest first)"),
                    ("changes", "string", "key = value lines put on every file; optional"),
                    ("width", "number", "each picture's width (default 640; the proportions stay)"),
                    ("montecarlo", "boolean", "path traced (slower, softer light)"),
                    ("count", "number", "at most this many files (default 24, at most 100)"),
                    ("name", "string", "the folder's name; optional"),
                    ("confirm_large", "boolean", "the user agreed to a long batch"),
                ],
                &[],
            ),
        )),
    ]
}

pub(super) fn call(opt: &Options, name: &str, a: &Value) -> Option<Result<Vec<Value>, String>> {
    Some(match name {
        "custom_formula" => custom_formula(opt, a),
        "import_map" => import_map(a),
        "export_3d" => export_3d(opt, a),
        "batch" => batch(opt, a),
        _ => return None,
    })
}

fn flag(a: &Value, k: &str) -> bool {
    a.get(k).and_then(Value::as_bool).unwrap_or(false)
}

fn timer(opt: &Options) -> impl Fn() -> bool + Sync {
    let t0 = Instant::now();
    let limit = Duration::from_secs(opt.max_secs);
    move || t0.elapsed() > limit || super::cancelled()
}

// ---------------------------------------------------------------------------
// custom formulas

/// The .m3f text of a formula from its parts (or `code` when it is a
/// whole file already).
fn m3f_text(code: &str, options: &str, description: &str) -> String {
    if code.to_ascii_uppercase().contains("[SOURCE]") {
        let mut t = code.trim_end().to_string();
        if !t.contains(MADE_HERE) {
            t.push_str(&format!("\n{MADE_HERE}\n"));
        }
        return t;
    }
    let mut t = String::from("[OPTIONS]\n.Version = 9\n.DEscale = 1\n.SIpow = 2\n");
    for l in options.lines().map(str::trim).filter(|l| !l.is_empty()) {
        t.push_str(&format!(".{}\n", l.trim_start_matches('.')));
    }
    t.push_str("[SOURCE]\n");
    t.push_str(code.trim());
    t.push_str("\n[END]\n\n");
    if !description.trim().is_empty() {
        t.push_str(description.trim());
        t.push('\n');
    }
    t.push_str(MADE_HERE);
    t.push('\n');
    t
}

fn custom_formula(opt: &Options, a: &Value) -> Result<Vec<Value>, String> {
    let name = arg_str(a, "name").ok_or("name is missing")?;
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') || name.len() > 60 {
        return Err("name: letters, digits, _ and - only (at most 60)".into());
    }
    let code = arg_str(a, "code").ok_or("code is missing")?;
    let text_ = m3f_text(code, arg_str(a, "options").unwrap_or(""), arg_str(a, "description").unwrap_or(""));
    let dir = opt.output.join("Formulas");
    // not a name that exists: a built-in formula, or a formula file that
    // is not one of ours
    if crate::formulas::Formula::default_for(name).is_some() {
        return Err(format!("{name} is a built-in formula: choose another name"));
    }
    if let Some(p) = crate::formulas::custom_path(name) {
        let ours = p.parent().is_some_and(|d| same_dir(d, &dir)) || std::fs::read_to_string(&p).is_ok_and(|t| t.contains(MADE_HERE));
        if !ours {
            return Err(format!("a formula {name} exists ({}): choose another name", p.display()));
        }
    }
    // it must compile (and its options be read) before it is saved
    let def = crate::m3f::M3f::parse(name, &text_).map_err(|e| format!("the formula does not compile: {e}"))?;
    if def.jit.is_none() {
        return Err("no [SOURCE] procedure found in the code".into());
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    crate::formulas::add_formula_dir_once(&dir);
    let path = dir.join(format!("{name}.m3f"));
    let earlier = std::fs::read_to_string(&path).ok();
    std::fs::write(&path, &text_).map_err(|e| format!("{}: {e}", path.display()))?;
    crate::formulas::forget_custom(name);
    // the test picture, before anything else is done with the formula
    let base = match arg_str(a, "file") {
        Some(f) => load(f)?.0,
        None => Scene::default(),
    };
    let mut sc = base.apply(&format!("[formula 1]\nname = {name}"))?;
    let f = 480.0 / sc.width.max(1) as f64;
    sc.scale_image(f);
    let (rgb, w, h) = match test_picture(opt, &sc) {
        Ok(p) => p,
        Err(e) => {
            // not kept as a formula: the text stays beside it to look at,
            // an earlier version that worked comes back
            let failed = dir.join(format!("{name}.failed.txt"));
            let _ = std::fs::write(&failed, &text_);
            match earlier {
                Some(t) => {
                    let _ = std::fs::write(&path, t);
                }
                None => {
                    let _ = std::fs::rename(&path, dir.join(format!("{name}.failed.m3f.txt")));
                }
            }
            crate::formulas::forget_custom(name);
            return Err(format!("the formula compiles, but its test picture failed: {e}. It was not kept as a formula (its text: {}).", failed.display()));
        }
    };
    let mut lines = vec![format!("Saved {} (compiles, and its test picture calculated).", path.display())];
    let opts: Vec<String> = def.options.iter().map(|o| o.name.clone()).collect();
    lines.push(format!(
        "Use it in `changes`: [formula 1] / name = {name}{}",
        if opts.is_empty() { String::new() } else { format!(" (its settings: {})", opts.join(", ")) }
    ));
    if flag(a, "install") {
        let target_dir = crate::appdirs::data_folder().join("M3Formulas");
        let target = target_dir.join(format!("{name}.m3f"));
        if target.exists() && !std::fs::read_to_string(&target).is_ok_and(|t| t.contains(MADE_HERE)) {
            return Err(format!("{} exists and is not one written here: choose another name", target.display()));
        }
        // (asked in the app itself where it can; else the assistant asked)
        if super::ask_user(&format!("Install the formula {name} into Mandelbulb3D's formulas ({})?", target_dir.display())) == Some(false) {
            lines.push("Not installed into the desktop program: the user said no.".into());
        } else {
            std::fs::create_dir_all(&target_dir).map_err(|e| format!("{}: {e}", target_dir.display()))?;
            std::fs::write(&target, &text_).map_err(|e| format!("{}: {e}", target.display()))?;
            lines.push(format!("Installed into the desktop program's formulas: {} (it shows in the formula lists after the program starts again).", target.display()));
        }
    }
    lines.push("The picture: a quick test of it (render it for the full look).".into());
    crate::log::info("mcp", &format!("custom formula {name} saved"));
    Ok(vec![text(&lines.join("\n")), image(&rgb, w, h)])
}

/// A new formula's test picture, with time limits a formula that never
/// ends cannot get past: first a tiny one on one thread (a loop without
/// end shows there and keeps only that one thread busy), then the picture.
fn test_picture(opt: &Options, sc: &Scene) -> Result<(Vec<u8>, usize, usize), String> {
    const ENDLESS: &str = "it did not finish: the code probably has a loop that never ends (a while or repeat whose condition stays true). The stuck calculation keeps part of the processor busy until the assistant's app starts mb3d again";
    let timed = |sc: Scene, w: usize, h: usize, threads: usize, limit: Duration| -> Result<(Vec<u8>, usize, usize), String> {
        let (tx, rx) = std::sync::mpsc::channel();
        let t0 = Instant::now();
        std::thread::spawn(move || {
            let cancel = move || t0.elapsed() > limit || super::cancelled();
            let _ = tx.send(crate::mutagen::preview_cancellable(&sc, w, h, false, threads, &cancel));
        });
        match rx.recv_timeout(limit + Duration::from_secs(5)) {
            Ok(Ok(p)) => Ok(p),
            Ok(Err(e)) if e == "cancelled" => Err(format!("stopped after {} s, too slow for a test picture", limit.as_secs())),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(ENDLESS.into()),
        }
    };
    let (w, h) = (sc.width.max(2) as usize, sc.height.max(2) as usize);
    timed(sc.clone(), 24, (24 * h / w).max(2), 1, Duration::from_secs(15))?;
    timed(sc.clone(), w, h, worker_threads(), Duration::from_secs(opt.max_secs.min(120)))
}

fn same_dir(a: &Path, b: &Path) -> bool {
    std::fs::canonicalize(a).ok().zip(std::fs::canonicalize(b).ok()).is_some_and(|(x, y)| x == y)
}

// ---------------------------------------------------------------------------
// maps

fn import_map(a: &Value) -> Result<Vec<Value>, String> {
    let p = super::home_path(arg_str(a, "picture").ok_or("picture is missing")?);
    let ext = super::ext_of(&p);
    if !["png", "jpg", "jpeg", "bmp", "pgm", "hdr"].contains(&ext.as_str()) {
        return Err("a picture: PNG, JPG, BMP, PGM or HDR".into());
    }
    let maps = crate::appdirs::data_folder().join("M3Maps");
    let r = crate::maps::import_picture(&p, &maps)?;
    let t = if r.copied {
        format!("Map number {} (copied to {}).", r.nr, r.file.display())
    } else {
        format!("Map number {} (it is a map already: {}).", r.nr, r.file.display())
    };
    let t = format!(
        "{t}\nUse it by number: the `Map nr` option of a height-map formula, diffuse_map = {0}, or map = {0} in a [light N] section.",
        r.nr
    );
    let mut out = vec![text(&t)];
    if let Ok((rgb, w, h)) = super::picture_rgb(&r.file) {
        out.push(image(&rgb, w, h));
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// 3D export

fn export_3d(opt: &Options, a: &Value) -> Result<Vec<Value>, String> {
    let file = arg_str(a, "file").ok_or("file is missing")?;
    let kind = arg_str(a, "kind").ok_or("kind is missing: mesh, voxels or depth")?.to_ascii_lowercase();
    let (sc, _) = load(file)?;
    std::fs::create_dir_all(&opt.output).map_err(|e| format!("{}: {e}", opt.output.display()))?;
    let large = |what: &str| super::agreed(a, what);
    // (the time counts from the user's agreement)
    let clock = || (timer(opt), Instant::now());
    let threads = worker_threads();
    match kind.as_str() {
        "mesh" => {
            let format = arg_str(a, "format").unwrap_or("obj").to_ascii_lowercase();
            if !["obj", "ply", "stl"].contains(&format.as_str()) {
                return Err("format: obj, ply or stl".into());
            }
            let mut mp = crate::mesh::MeshParams {
                resolution: arg_num(a, "resolution").unwrap_or(256.0).round().clamp(32.0, 1024.0) as usize,
                colors: flag(a, "colors") && format != "stl",
                smooth: arg_num(a, "smooth").unwrap_or(0.0).clamp(0.0, 50.0) as u32,
                ..Default::default()
            };
            if mp.resolution > 512 && !large(&format!("Export a mesh of resolution {}? It takes long and the file gets large.", mp.resolution))? {
                return Err(format!("a mesh of resolution {} takes long and gets large: ask the user, then pass confirm_large: true", mp.resolution));
            }
            let (cancel, t0) = clock();
            if let Some(v) = arg_num(a, "sharpness") {
                mp.sharpness = v.clamp(0.01, 100.0);
            }
            if let Some(v) = arg_num(a, "scale") {
                mp.scale = v.clamp(1e-6, 100.0);
            }
            let mesh = crate::mesh::trace(&sc, &mp, threads, &|d, n| super::progress(d, n, "tracing the mesh"), &cancel)?;
            if cancel() {
                return Err(format!("stopped after the time limit of {} minutes set for assistants: a lower resolution", opt.max_secs / 60));
            }
            if mesh.faces.is_empty() {
                return Err("no surface found in the traced cube: a larger scale, or another sharpness".into());
            }
            let stem = clean(arg_str(a, "name").map(String::from).as_deref().unwrap_or(&format!("{} mesh", stem_of(file))));
            let path = free_path(&opt.output, &stem, &format);
            mesh.save(&path)?;
            let (e, open, _) = mesh.edge_stats();
            let t = format!(
                "Exported {} with {} vertices and {} triangles{} in {:.0} s (a {}^3 grid).",
                path.display(),
                mesh.vertices.len(),
                mesh.faces.len(),
                if open == 0 { ", closed".to_string() } else { format!(", {open} of {e} edges open") },
                t0.elapsed().as_secs_f64(),
                mp.resolution
            );
            crate::log::info("mcp", &t);
            let (rgb, w, h) = mesh_picture(&mesh, 512, 512);
            Ok(vec![text(&format!("{t} The picture: the mesh, shaded grey.")), image(&rgb, w, h)])
        }
        "voxels" | "voxel" => {
            let slices = arg_num(a, "slices").unwrap_or(256.0).round().clamp(16.0, 2048.0) as u32;
            if slices > 512 && !large(&format!("Export {slices} voxel slices? It takes long."))? {
                return Err(format!("{slices} slices take long: ask the user, then pass confirm_large: true"));
            }
            let (cancel, t0) = clock();
            let vp = crate::voxel::VoxelParams::from_scene(&sc, slices);
            let stem = clean(arg_str(a, "name").map(String::from).as_deref().unwrap_or(&format!("{} voxels", stem_of(file))));
            let dir = (1..10_000)
                .map(|i| opt.output.join(if i == 1 { stem.clone() } else { format!("{stem} {i}") }))
                .find(|d| !d.exists())
                .ok_or("no free folder name")?;
            std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            let n = crate::voxel::export(&sc, &vp, &dir, &stem, threads, &|d, n| super::progress(d as usize, n as usize, "calculating the slices"), &cancel)?;
            if cancel() {
                return Err(format!("stopped after the time limit of {} minutes set for assistants: fewer slices", opt.max_secs / 60));
            }
            let t = format!("Exported {n} slices (1 bit PNG, white = object) into {} in {:.0} s.", dir.display(), t0.elapsed().as_secs_f64());
            crate::log::info("mcp", &t);
            let mut out = vec![text(&format!("{t} The picture: the slices seen from the front, nearer brighter."))];
            if let Ok((rgb, w, h)) = crate::voxel::preview(&sc, &vp, 256, threads) {
                out.push(image(&rgb, w, h));
            }
            Ok(out)
        }
        "depth" | "heightmap" | "height_map" => {
            let mut sc = sc;
            if let Some(w) = arg_num(a, "width") {
                let f = w.round().clamp(32.0, 8192.0) / sc.width.max(1) as f64;
                sc.scale_image(f);
            }
            let px = sc.width as u64 * sc.height as u64;
            if px > opt.max_pixels && !large(&format!("Calculate a depth map of {} x {} pixels? It can take long.", sc.width, sc.height))? {
                return Err(format!("{} x {} pixels are above the limit for assistants: ask the user, then pass confirm_large: true", sc.width, sc.height));
            }
            let (cancel, t0) = clock();
            let (_, g) = crate::render::calculate_with(&sc, &|_, _| {}, &crate::render::no_stage, &cancel, 0, None, None)?;
            if cancel() {
                return Err(format!("stopped after the time limit of {} minutes set for assistants", opt.max_secs / 60));
            }
            let (w, h) = (sc.width as usize, sc.height as usize);
            let (z, w, h) = crate::frames::depth_of(&g, w, h, 1);
            // the object over the whole range, the background 0
            let (lo, hi) = z.iter().filter(|&&v| v > 0).fold((u16::MAX, 0u16), |(l, h), &v| (l.min(v), h.max(v)));
            let span = (hi as f64 - lo as f64).max(1.0);
            let z: Vec<u16> = z.iter().map(|&v| if v == 0 { 0 } else { (1.0 + (v - lo) as f64 / span * 65534.0).round() as u16 }).collect();
            let stem = clean(arg_str(a, "name").map(String::from).as_deref().unwrap_or(&format!("{} depth", stem_of(file))));
            let path = free_path(&opt.output, &stem, "png");
            crate::png::write_gray16(&path.to_string_lossy(), w, h, &z).map_err(|e| format!("{}: {e}", path.display()))?;
            let t = format!("Saved the depth picture {} ({w} x {h}, 16 bit grey, near = bright, background black) in {:.0} s.", path.display(), t0.elapsed().as_secs_f64());
            crate::log::info("mcp", &t);
            let rgb: Vec<u8> = z.iter().flat_map(|&v| [(v >> 8) as u8; 3]).collect();
            Ok(vec![text(&t), image(&rgb, w, h)])
        }
        o => Err(format!("kind {o}: mesh, voxels or depth")),
    }
}

/// A grey picture of a mesh from the front, a little from above and the
/// side (flat shading, z-buffer), for the assistant to see the export.
fn mesh_picture(m: &crate::mesh::Mesh, w: usize, h: usize) -> (Vec<u8>, usize, usize) {
    let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
    for v in &m.vertices {
        for k in 0..3 {
            lo[k] = lo[k].min(v[k] as f64);
            hi[k] = hi[k].max(v[k] as f64);
        }
    }
    let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0];
    let size = (0..3).map(|k| hi[k] - lo[k]).fold(1e-12, f64::max);
    let (ay, ax) = (30f64.to_radians(), 20f64.to_radians());
    let tf = |v: &[f32; 3]| {
        let (x, y, z) = (v[0] as f64 - c[0], v[1] as f64 - c[1], v[2] as f64 - c[2]);
        let (x, z) = (x * ay.cos() + z * ay.sin(), -x * ay.sin() + z * ay.cos());
        let (y, z) = (y * ax.cos() - z * ax.sin(), y * ax.sin() + z * ax.cos());
        [x / size, y / size, z / size]
    };
    let pts: Vec<[f64; 3]> = m.vertices.iter().map(tf).collect();
    let s = w.min(h) as f64 * 0.9;
    let scr = |p: &[f64; 3]| [w as f64 / 2.0 + p[0] * s, h as f64 / 2.0 - p[1] * s, p[2]];
    let mut zb = vec![f64::MAX; w * h];
    let mut rgb = vec![28u8; w * h * 3];
    let light = {
        let l = [-0.4f64, 0.6, -0.7];
        let n = (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt();
        [l[0] / n, l[1] / n, l[2] / n]
    };
    for f in &m.faces {
        let (p0, p1, p2) = (pts[f[0] as usize], pts[f[1] as usize], pts[f[2] as usize]);
        let u = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
        let v = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
        let mut n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        let nl = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if nl < 1e-30 {
            continue;
        }
        n = [n[0] / nl, n[1] / nl, n[2] / nl];
        // (two-sided: the side facing the viewer, who looks along +z)
        if n[2] > 0.0 {
            n = [-n[0], -n[1], -n[2]];
        }
        let shade = 0.18 + 0.82 * (n[0] * light[0] + n[1] * light[1] + n[2] * light[2]).max(0.0);
        let g = (shade.min(1.0) * 235.0) as u8;
        let (a0, a1, a2) = (scr(&p0), scr(&p1), scr(&p2));
        let x0 = a0[0].min(a1[0]).min(a2[0]).floor().max(0.0) as usize;
        let x1 = (a0[0].max(a1[0]).max(a2[0]).ceil() as isize).min(w as isize - 1);
        let y0 = a0[1].min(a1[1]).min(a2[1]).floor().max(0.0) as usize;
        let y1 = (a0[1].max(a1[1]).max(a2[1]).ceil() as isize).min(h as isize - 1);
        if x1 < 0 || y1 < 0 {
            continue;
        }
        let area = (a1[0] - a0[0]) * (a2[1] - a0[1]) - (a2[0] - a0[0]) * (a1[1] - a0[1]);
        if area.abs() < 1e-12 {
            continue;
        }
        for y in y0..=y1 as usize {
            for x in x0..=x1 as usize {
                let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                let b0 = ((a1[0] - px) * (a2[1] - py) - (a2[0] - px) * (a1[1] - py)) / area;
                let b1 = ((a2[0] - px) * (a0[1] - py) - (a0[0] - px) * (a2[1] - py)) / area;
                let b2 = 1.0 - b0 - b1;
                if b0 < 0.0 || b1 < 0.0 || b2 < 0.0 {
                    continue;
                }
                let z = b0 * a0[2] + b1 * a1[2] + b2 * a2[2];
                let i = y * w + x;
                if z < zb[i] {
                    zb[i] = z;
                    rgb[i * 3..i * 3 + 3].copy_from_slice(&[g, g, g]);
                }
            }
        }
    }
    (rgb, w, h)
}

// ---------------------------------------------------------------------------
// batch

fn batch(opt: &Options, a: &Value) -> Result<Vec<Value>, String> {
    let n_max = arg_num(a, "count").unwrap_or(24.0).clamp(1.0, 100.0) as usize;
    let mut files: Vec<PathBuf> = match (a.get("files"), arg_str(a, "folder")) {
        (Some(Value::Arr(v)), _) if !v.is_empty() => v.iter().filter_map(Value::as_str).map(super::home_path).collect(),
        (_, Some(folder)) => {
            let dir = super::home_path(folder);
            let mut v: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(&dir)
                .map_err(|e| format!("{}: {e}", dir.display()))?
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file() && crate::batch::is_param_file(p))
                .map(|p| (std::fs::metadata(&p).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), p))
                .collect();
            v.sort_by(|x, y| y.0.cmp(&x.0));
            v.into_iter().map(|(_, p)| p).collect()
        }
        _ => return Err("give `files` (a list of parameter files) or `folder`".into()),
    };
    if files.is_empty() {
        return Err("no parameter files to render".into());
    }
    files.truncate(n_max);
    let width = arg_num(a, "width").unwrap_or(640.0).round().clamp(32.0, 7680.0);
    let changes = arg_str(a, "changes").unwrap_or("");
    let mc = flag(a, "montecarlo");
    // the scenes first: a broken file or change is reported before
    // anything is calculated
    let mut scenes = Vec::new();
    let mut lines = Vec::new();
    for (i, p) in files.iter().enumerate() {
        let r = load(&p.to_string_lossy()).and_then(|(sc, _)| if changes.is_empty() { Ok(sc) } else { sc.apply(changes) });
        match r {
            Ok(mut sc) => {
                sc.scale_image(width / sc.width.max(1) as f64);
                scenes.push((i, p.clone(), sc));
            }
            Err(e) => lines.push(format!("{:2}. {} (not rendered: {e})", i + 1, p.display())),
        }
    }
    let total: f64 = scenes.iter().map(|(_, _, s)| s.width as f64 * s.height as f64).sum();
    if total > 60e6 && !super::agreed(a, &format!("Render {} pictures, {:.0} megapixels in all? It can take long.", scenes.len(), total / 1e6))? {
        return Err(format!(
            "{} pictures of {width} pixels' width are {:.0} megapixels in all, above the 60 set for assistants: ask the user, then pass confirm_large: true",
            scenes.len(),
            total / 1e6
        ));
    }
    let stem = clean(arg_str(a, "name").unwrap_or("batch"));
    let dir = (1..10_000)
        .map(|i| opt.output.join(if i == 1 { stem.clone() } else { format!("{stem} {i}") }))
        .find(|d| !d.exists())
        .ok_or("no free folder name")?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let cancel = timer(opt);
    let t0 = Instant::now();
    let mut pics: Vec<(usize, Vec<u8>, usize, usize)> = Vec::new();
    let count = scenes.len();
    for (at, (i, p, sc)) in scenes.into_iter().enumerate() {
        super::progress(at, count, "rendering the files");
        if cancel() {
            lines.push(format!("{:2}. {} (not rendered: the time limit was reached)", i + 1, p.display()));
            continue;
        }
        let rgb = if mc {
            super::montecarlo(&sc, a, true, &cancel).map(|(rgb, _)| rgb)
        } else {
            crate::render::calculate_with(&sc, &|_, _| {}, &crate::render::no_stage, &cancel, 2, None, None).map(|(cp, g)| crate::render::paint(&sc, &cp, &g))
        };
        let (w, h) = (sc.width as usize, sc.height as usize);
        match rgb {
            Ok(rgb) if !cancel() => {
                let out = free_path(&dir, &clean(&stem_of(&p.to_string_lossy())), "png");
                crate::png::write_rgb(&out.to_string_lossy(), w, h, &rgb).map_err(|e| format!("{}: {e}", out.display()))?;
                lines.push(format!("{:2}. {} -> {}", i + 1, p.display(), out.display()));
                pics.push((i, rgb, w, h));
            }
            Ok(_) => lines.push(format!("{:2}. {} (stopped: the time limit was reached)", i + 1, p.display())),
            Err(e) => lines.push(format!("{:2}. {} (failed: {e})", i + 1, p.display())),
        }
    }
    lines.sort_by_key(|l| l.trim_start().split('.').next().and_then(|n| n.parse::<usize>().ok()).unwrap_or(0));
    let t = format!(
        "Batch: {} of {} files rendered into {} in {:.0} s; on the sheet numbered left to right, top to bottom:\n{}",
        pics.len(),
        files.len(),
        dir.display(),
        t0.elapsed().as_secs_f64(),
        lines.join("\n")
    );
    crate::log::info("mcp", &format!("batch: {} pictures into {}", pics.len(), dir.display()));
    let mut out = vec![text(&t)];
    if !pics.is_empty() {
        let (rgb, w, h) = sheet(&pics);
        out.push(image(&rgb, w, h));
    }
    Ok(out)
}

/// The pictures side by side, 4 to a row, each shrunk to 200 x 150.
fn sheet(pics: &[(usize, Vec<u8>, usize, usize)]) -> (Vec<u8>, usize, usize) {
    let (tw, th) = (200usize, 150usize);
    let cols = 4usize.min(pics.len()).max(1);
    let rows = pics.len().div_ceil(cols);
    let (sw, sh) = (cols * (tw + 6) + 6, rows * (th + 6) + 6);
    let mut out = vec![32u8; sw * sh * 3];
    for (k, (_, rgb, w, h)) in pics.iter().enumerate() {
        let (t, w2, h2) = crate::history::downscale(rgb, *w, *h, tw, th);
        let (x0, y0) = (6 + (k % cols) * (tw + 6), 6 + (k / cols) * (th + 6));
        let (ox, oy) = (x0 + (tw - w2.min(tw)) / 2, y0 + (th - h2.min(th)) / 2);
        for y in 0..h2.min(th) {
            let d = ((oy + y) * sw + ox) * 3;
            let s = y * w2 * 3;
            out[d..d + w2.min(tw) * 3].copy_from_slice(&t[s..s + w2.min(tw) * 3]);
        }
    }
    (out, sw, sh)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_formula_is_made_of_its_parts_and_compiles() {
        let t = m3f_text(
            "procedure Twist(var x, y, z, w: Double; PIteration3D: TPIteration3D);\nvar r: Double;\nbegin\n  r := Sqrt(x*x + y*y);\n  x := x * Power + PIteration3D^.J1;\n  y := y * Power + PIteration3D^.J2;\n  z := z * Power + PIteration3D^.J3 + r * 0.1;\nend;",
            "Double Power = 2",
            "A test.",
        );
        assert!(t.contains(".Double Power = 2") && t.contains(MADE_HERE));
        let def = crate::m3f::M3f::parse("Twist", &t).unwrap();
        assert!(def.jit.is_some());
        assert_eq!(def.options.len(), 1);
    }

    #[test]
    fn a_formula_that_does_not_compile_says_why() {
        let t = m3f_text("procedure Bad(var x, y, z, w: Double; PIteration3D: TPIteration3D);\nbegin\n  x := y +;\nend;", "", "");
        assert!(crate::m3f::M3f::parse("Bad", &t).is_err());
    }

    #[test]
    fn a_mesh_picture_shows_the_mesh() {
        let m = crate::mesh::Mesh {
            vertices: vec![[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [0.0, 1.0, 0.0]],
            faces: vec![[0, 1, 2]],
            colors: None,
        };
        let (rgb, w, h) = mesh_picture(&m, 64, 64);
        assert_eq!(rgb.len(), w * h * 3);
        assert!(rgb.iter().any(|&v| v > 60));
    }
}
