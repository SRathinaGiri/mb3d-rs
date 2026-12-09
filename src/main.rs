//! Command line front end: `mb3d [options] [scene.m3s]`

use mb3d::sync::Locked;
use mb3d::formulas::Formula;
use mb3d::scene::Scene;
use std::io::Write;
use std::process::ExitCode;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Instant;

const USAGE: &str = "\
mb3d - Mandelbulb3D renderer (Rust port)

USAGE:
    mb3d [OPTIONS] [SCENE_FILE]                                    render one image
    mb3d animate ANIMATION | KEYFRAME_FILES... [OPTIONS]           render an animation
    mb3d batch FILES... | --list LISTFILE [OPTIONS]                render many files
    mb3d voxel FILE [OPTIONS]                                      voxel slices (PNG stack)
    mb3d mesh FILE -o mesh.obj|.ply|.stl [OPTIONS]                 triangle mesh
    mb3d splat FILE -o splats.ply [OPTIONS]                        Gaussian splats (Blender, splat viewers)
    mb3d orbit-trails FILE [-o image.png] [OPTIONS]                luminous density of formula paths
    mb3d glow-shell FILE [-o image.png] [OPTIONS]                  luminous density around dIFS shapes
    mb3d inverse-points FILE [-o image.png] [OPTIONS]              verified Chaos Game points (experimental)
    mb3d mutagen FILE [-o DIR] [OPTIONS]                           random variations
    mb3d montecarlo FILE [-o image.png] [OPTIONS]                  path traced image
    mb3d swarm worker DIR | list DIR                               share rendering through a shared folder
    mb3d resume [--clear [KEY]] [--m3i KEY FILE]                   unfinished renders kept for continuing
    mb3d serve                                                     the engine for other programs (JSON lines)
    mb3d vr360 FILE.mp4|FILE.jpg [-o OUT] [--stereo mono|tb|lr]    mark a 360 video or photo for VR players
    mb3d benchmark [--cpu]                                         the fixed benchmark scene, a result to post
    (mb3d animate --help, mb3d batch --help, ...)

SCENE_FILE is an INI-style scene description (.m3s; --save-scene writes one), a
Mandelbulb3D parameter file (.m3p), image file (.m3i, parameters only), a
text file containing MB3D text parameters (Mandelbulb3Dv18{...}) or a
Mandelbulber settings file (.fract: the camera and the formulas both
programs share; what was not carried over is listed).
Without a scene file the preset for --formula is rendered (run without any
arguments, mb3d renders the \"Integer Power\" preset to mb3d.png).
An option's value follows it (--width 800) or is joined with = (--width=800).

OPTIONS:
    -f, --formula <NAME>     Built-in formula preset (default: \"Integer Power\")
    -W, --width <N>          Image width
    -H, --height <N>         Image height
    -i, --iterations <N>     Max iterations
        --scale <F>          Scale the image size (e.g. 0.1 for a preview of a .m3p)
        --aa <N>             Anti-aliasing: render N times larger and downsample
    -o, --output <FILE>      Output PNG (default: mb3d.png); - writes it to the standard output;
                             a name ending in .exr writes OpenEXR: colours in floating point
                             (not clipped above white) with the layers A (opacity), Z (depth)
                             and N.X, N.Y, N.Z (normals)
        --depth <FILE>       Also write a 16 bit depth map PNG
        --transparent        PNG with a transparent background (soft edges with --aa)
        --denoise <SIGMA>    Noise filter on the picture (DCT denoising as GIMP's Denoise DCT):
                             the strength of the noise to remove, e.g. 4 (1..30)
        --bits <8|16>        Colour depth of the PNG: 16 keeps the colours as calculated,
                             before MB3D's rounding to 8 bit (smooth gradients for
                             editing; single pictures, not tiles or stereo pairs)
    -s, --set <KEY=VALUE>    Override a scene key (may be repeated)
    -t, --threads <N>        Number of threads (default: all cores)
        --auto-color         Fit the colour range to the rendered surface
        --stats              Print G-buffer statistics
        --cpu                Calculate on the CPU only (by default the graphics
                             card and the CPU share the scenes the card
                             supports; MB3D_GPU=0 also switches the card off)
        --card               Calculate on the graphics card only (waits for its
                             shaders; the CPU takes the scenes it cannot do)
        --save-scene <FILE>  Write the final scene as .m3s text (e.g. to convert a .m3p)
        --save-text <FILE>   Write MB3D text parameters (Mandelbulb3Dv18{...})
        --save-m3p <FILE>    Write a MB3D parameter file (.m3p); parameter inputs are
                             copied unchanged, .m3s scenes are encoded
        --tiles <CxR>        Tiled rendering: calculate the image in C x R tiles one after
                             another (less memory for big images) and stitch them
        --tile <C,R>         Only render tile C,R (1-based) of --tiles; with --save-m3p
                             this writes a MB3D tile parameter file
        --render             Also render when converting with --save-scene/--save-text/--save-m3p
        --stereo-pair <LAYOUT>  Render the left and the right eye image (MB3D's stereo
                             modes, see -s stereo_screen=width,distance,min) and combine
                             them: parallel, cross, anaglyph or top-bottom; with
                             optic=2 (panorama) a 360 degree stereo panorama for VR
                             (each ray's eye turned with it), usually top-bottom
    -q, --quiet              No progress output
        --fresh              Start again, also when an unfinished render of the same
                             picture was kept (by default it continues; mb3d resume)
        --no-resume          Keep no checkpoint of this render
        --swarm <DIR>        Render the picture in tiles (--tiles CxR) with the swarm:
                             the instances that watch this shared folder (mb3d swarm --help)
        --formulas <DIR>     Directory with .m3f formula files (also: MB3D_FORMULAS;
                             M3Formulas in the current folder, in ~/.local/share/mb3d-rs
                             (your own, before the shipped ones), next to the program,
                             in /usr/share/mb3d-rs, next to the parameter file's folder
                             and in ~/mb3d-rs is searched too)
        --maps <DIR>         Directory with maps and background pictures (also: MB3D_MAPS;
                             M3Maps next to the formula directory is searched too)
        --list-formulas      List the built-in formulas and their options
        --list-cards         List the graphics cards found
    -h, --help               Show this help
    -V, --version            Show the version

Progress is shown only when the error output is a terminal (not in logs or
pipes); the results are reported either way.

EXIT STATUS:
    0  success
    1  the calculation or another step failed
    2  wrong command line (unknown option, missing or bad value, no file)
    3  the scene or parameter file could not be read
    4  a result file could not be written
";

fn main() -> ExitCode {
    #[cfg(feature = "gpu")]
    mb3d::gpu::use_own_driver_cache();
    // a panic goes to mb3d_crash.txt as well (see crash.rs): a swarm
    // worker or an animation running on its own leaves a trace
    mb3d::crash::install("mb3d");
    // the command line's runs go to the log too (a swarm worker, a batch
    // or an animation running unwatched), without a session lock
    mb3d::log::init("cli", false);
    mb3d::log::session_start("mb3d");
    if std::env::var("MB3D_360_CAMERA_TAG").is_ok_and(|v| v.trim() == "0") {
        mb3d::vr::set_camera_tag(false);
    }
    let r = run();
    // a shader still compiling in the background is finished and cached
    // before the program ends, however long it takes (see
    // gpu::wait_compiles); MB3D_COMPILE_WAIT_SECS limits the wait
    #[cfg(feature = "gpu")]
    mb3d::gpu::wait_compiles(mb3d::gpu::compile_wait_limit());
    match r {
        Ok(()) => {
            mb3d::log::end("the run ended");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            mb3d::log::error("session", &e);
            mb3d::log::end(&format!("the run ended with exit status {}", EXIT.load(Ordering::Relaxed)));
            ExitCode::from(EXIT.load(Ordering::Relaxed))
        }
    }
}

/// The exit status of an error (see EXIT STATUS in the help): 2 while the
/// arguments are read, 1 after [`args_read`]; [`input_err`] and
/// [`output_err`] set 3 and 4.
static EXIT: AtomicU8 = AtomicU8::new(2);

/// The command line was read: errors from now on are not usage errors.
fn args_read() {
    EXIT.store(1, Ordering::Relaxed);
}

/// Options that do not go together, found after [`args_read`] (exit
/// status 2).
fn usage_err(msg: &str) -> String {
    EXIT.store(2, Ordering::Relaxed);
    msg.to_string()
}

/// The arguments with `--name=value` written as `--name value`, as
/// most programs take them (the options here read their value from the
/// next argument).
fn split_equals(args: impl Iterator<Item = String>) -> Vec<String> {
    let mut out = Vec::new();
    for a in args {
        match a.strip_prefix("--").and_then(|r| r.split_once('=')) {
            Some((n, v)) if !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') => {
                out.push(format!("--{n}"));
                out.push(v.to_string());
            }
            _ => out.push(a),
        }
    }
    out
}

/// An option the command does not know: one line with it, the nearest
/// option of the command's help when one is near (a typing slip), and the
/// command that lists them all (the whole help after the error scrolled
/// the error away).
fn unknown_option(o: &str, usage: &str, help: &str) -> String {
    match nearest_option(o, usage) {
        Some(n) => usage_err(&format!("unknown option {o} (did you mean {n}?); {help} lists the options")),
        None => usage_err(&format!("unknown option {o}; {help} lists the options")),
    }
}

/// The long option of `usage` nearest to `o`: at most two letters
/// different, or `o` the beginning of exactly one of them.
fn nearest_option(o: &str, usage: &str) -> Option<String> {
    let mut opts: Vec<&str> = Vec::new();
    for (i, _) in usage.match_indices("--") {
        let rest = &usage[i + 2..];
        let n = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).unwrap_or(rest.len());
        if n > 0 && !opts.contains(&&usage[i..i + 2 + n]) {
            opts.push(&usage[i..i + 2 + n]);
        }
    }
    let o = o.split('=').next().unwrap_or(o);
    let dist = |a: &str, b: &str| -> usize {
        let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
        let mut row: Vec<usize> = (0..=b.len()).collect();
        for i in 1..=a.len() {
            let mut prev = row[0];
            row[0] = i;
            for j in 1..=b.len() {
                let cur = row[j];
                row[j] = (prev + (a[i - 1] != b[j - 1]) as usize).min(row[j] + 1).min(row[j - 1] + 1);
                prev = cur;
            }
        }
        row[b.len()]
    };
    let best = opts.iter().map(|p| (dist(o, p), *p)).filter(|(d, _)| *d <= 2).min_by_key(|(d, _)| *d);
    if let Some((_, p)) = best {
        return Some(p.to_string());
    }
    let starting: Vec<&&str> = opts.iter().filter(|p| o.len() >= 4 && p.starts_with(o)).collect();
    (starting.len() == 1).then(|| starting[0].to_string())
}

/// A scene or parameter file could not be read (exit status 3).
fn input_err(e: impl std::fmt::Display) -> String {
    EXIT.store(3, Ordering::Relaxed);
    e.to_string()
}

/// A result could not be written (exit status 4).
fn output_err(path: &str, e: impl std::fmt::Display) -> String {
    EXIT.store(4, Ordering::Relaxed);
    format!("{path}: {e}")
}

/// Writes MB3D parameters as a file (`m3p`) and as text parameters
/// (`text`, under `title`), each where a path is given.
fn save_params(raw: &[u8], title: &str, m3p: Option<&str>, text: Option<&str>, quiet: bool) -> Result<(), String> {
    if let Some(f) = m3p {
        std::fs::write(f, raw).map_err(|e| output_err(&f, e))?;
        if !quiet {
            mb3d::elog!("  wrote parameters {f}");
        }
    }
    if let Some(f) = text {
        std::fs::write(f, mb3d::m3p::raw_to_text(raw, title)).map_err(|e| output_err(&f, e))?;
        if !quiet {
            mb3d::elog!("  wrote text parameters {f}");
        }
    }
    Ok(())
}

/// Writes a result file; "-" writes it to the standard output (pipes).
fn write_out(path: &str, data: &[u8]) -> Result<(), String> {
    let r = if path == "-" {
        let mut o = std::io::stdout().lock();
        o.write_all(data).and_then(|_| o.flush())
    } else {
        std::fs::write(path, data)
    };
    r.map_err(|e| output_err(path, e))
}

/// Writes an 8 bit RGB picture of `sc` as PNG, or JPEG for a .jpg / .jpeg
/// name (to the standard output for "-"); a 360 panorama gets the tags of
/// 360 photos ([`mb3d::vr::encode_picture_for`]).
fn write_png(path: &str, sc: &mb3d::Scene, w: usize, h: usize, rgb: &[u8]) -> Result<(), String> {
    write_out(path, &mb3d::vr::encode_picture_for(sc, std::path::Path::new(path), w, h, rgb, 95))
}

const VR360_USAGE: &str = "\
mb3d vr360 - mark a 360 degree video or photo for VR headsets and 360 viewers

USAGE:
    mb3d vr360 FILE [-o OUTPUT] [--stereo mono|tb|lr]

An MP4 (H.264, H.265, VP9, AV1) gets the Spherical Video V2 metadata of an
equirectangular video (YouTube, Meta Quest, VLC show it as a sphere): mono, or
stereo with the eyes top-bottom (tb, the left eye on top: mb3d animate --vr
with --stereo pair) or side by side (lr). A JPEG of a 360 panorama (2:1) gets
the Photo Sphere XMP (Facebook, Google Photos and photo viewers show it as a
360 photo; stereo 360 photos are not a thing they take) and the EXIF camera of a
360 camera (Make RICOH, Model RICOH THETA S), the tag Facebook's upload goes
by. Rendered 360 panoramas (optic=2, 2:1) get both tags in JPEG and PNG files;
MB3D_360_CAMERA_TAG=0 leaves the camera tag out.

The file is changed in place unless -o names another. The name tag that
players without metadata go by (_360, _360_TB) is up to you.

OPTIONS:
    -o, --output <FILE>   Write the result there (default: the file itself)
        --stereo <S>      mono (default), tb or lr (videos)
";

/// `mb3d benchmark`: the fixed scene on the processor and the card, the
/// result as text.
fn bench_cmd(argv: &[String]) -> Result<(), String> {
    let mut card = true;
    for a in argv {
        match a.as_str() {
            "-h" | "--help" => {
                println!("mb3d benchmark [--cpu]\n\nRenders the benchmark scene (Integer Power, 640 x 512, 120 iterations, the main pass)\non the processor and, unless --cpu is given, on the graphics card, and prints the\ntimes with the processor's and the card's names, as a result to post.");
                return Ok(());
            }
            "--cpu" => card = false,
            o => return Err(usage_err(&format!("unknown option {o}"))),
        }
    }
    args_read();
    let r = mb3d::bench::run(card, &|s| mb3d::elog!("  {s} ..."), &|| false)?;
    println!("{}", r.text());
    Ok(())
}

fn vr360_cmd(argv: &[String]) -> Result<(), String> {
    let (mut file, mut out, mut st) = (None::<String>, None::<String>, mb3d::vr::Stereo::Mono);
    let mut args = argv.iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => {
                print!("{VR360_USAGE}");
                return Ok(());
            }
            "-o" | "--output" => out = Some(args.next().ok_or("--output needs a value")?.clone()),
            "--stereo" => st = mb3d::vr::Stereo::parse(args.next().ok_or("--stereo needs a value")?)?,
            f if !f.starts_with('-') && file.is_none() => file = Some(f.to_string()),
            o => return Err(format!("unknown option '{o}' (mb3d vr360 --help)")),
        }
    }
    let file = file.ok_or("give the video or photo file (mb3d vr360 --help)")?;
    args_read();
    let out = out.unwrap_or_else(|| file.clone());
    let what = mb3d::vr::mark_file(std::path::Path::new(&file), std::path::Path::new(&out), st).map_err(input_err)?;
    mb3d::elog!("{out}: {what}");
    Ok(())
}

/// `--gpu` / `--cpu`: the main calculation on the graphics card or not.
fn use_gpu(on: bool) {
    #[cfg(feature = "gpu")]
    mb3d::gpu::set_enabled(on);
    #[cfg(not(feature = "gpu"))]
    if on {
        mb3d::elog!("  --gpu: this program was built without the GPU support (cargo feature \"gpu\"), using the CPU");
    }
}

/// `--fresh` / `--no-resume`: what a render does with the checkpoint of an
/// unfinished one (by default it continues it).
static RESUME: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);

fn resume_policy() -> mb3d::checkpoint::Policy {
    match RESUME.load(std::sync::atomic::Ordering::Relaxed) {
        0 => mb3d::checkpoint::Policy::Off,
        2 => mb3d::checkpoint::Policy::Fresh,
        _ => mb3d::checkpoint::Policy::Continue,
    }
}

/// The options of every render command for its checkpoint: true when `a`
/// is one of them.
fn resume_option(a: &str) -> bool {
    let v = match a {
        "--no-resume" => 0,
        "--fresh" => 2,
        _ => return false,
    };
    RESUME.store(v, std::sync::atomic::Ordering::Relaxed);
    true
}

/// The name an output's checkpoint is listed with: the file name.
fn ck_name(output: &str) -> String {
    std::path::Path::new(output).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| output.to_string())
}

/// Says that a render continues an unfinished one.
fn resumed_note(ck: Option<&mb3d::checkpoint::Store>, what: &str, quiet: bool) {
    if let Some(s) = ck.filter(|s| s.resumed() > 0) {
        if !quiet {
            mb3d::elog!("  continuing an unfinished render: {} of {} {what} were done (--fresh starts again)", s.resumed(), s.spec().units);
        }
    }
}

fn run() -> Result<(), String> {
    #[cfg(feature = "gpu")]
    mb3d::gpu::set_enabled(mb3d::gpu::default_on());
    let all: Vec<String> = split_equals(std::env::args().skip(1));
    // no arguments at all: render the default preset (with a hint to the help)
    if all.is_empty() {
        mb3d::elog!("no scene file: rendering the \"Integer Power\" preset to mb3d.png (mb3d --help shows the options)");
    }
    match all.first().map(String::as_str) {
        Some("animate") | Some("anim") => return animate(&all[1..]),
        Some("batch") => return batch(&all[1..]),
        Some("voxel") | Some("voxels") => return voxel_cmd(&all[1..]),
        Some("mesh") => return mesh_cmd(&all[1..]),
        Some("splat") | Some("splats") => return splat_cmd(&all[1..]),
        Some("orbit-trails") => return orbit_trails_cmd(&all[1..]),
        Some("glow-shell") => return glow_shell_cmd(&all[1..]),
        Some("inverse-points") => return inverse_points_cmd(&all[1..]),
        Some("mutagen") => return mutagen_cmd(&all[1..]),
        Some("montecarlo") | Some("mc") => return mc_cmd(&all[1..]),
        Some("swarm") => return swarm_cmd(&all[1..]),
        Some("resume") => return resume_cmd(&all[1..]),
        Some("mcp") => return mcp_cmd(&all[1..]),
        Some("serve") => return serve_cmd(&all[1..]),
        Some("vr360") | Some("vr") => return vr360_cmd(&all[1..]),
        Some("benchmark") | Some("bench") => return bench_cmd(&all[1..]),
        _ => {}
    }
    let mut args = all.clone().into_iter();
    let mut formula: Option<String> = None;
    let mut scene_file: Option<String> = None;
    let mut output = "mb3d.png".to_string();
    let mut depth: Option<String> = None;
    let mut overrides: Vec<String> = Vec::new();
    let (mut quiet, mut stats, mut auto_color) = (false, false, false);
    let mut save_scene: Option<String> = None;
    let (mut save_text, mut save_m3p): (Option<String>, Option<String>) = (None, None);
    let mut render_too = false;
    let mut scale: Option<f64> = None;
    let mut aa: usize = 1;
    let mut bits16 = false;
    let mut denoise = 0f32;
    let mut transparent = false;
    let mut stereo_pair: Option<mb3d::render::StereoLayout> = None;
    let mut swarm: Option<String> = None;
    while let Some(a) = args.next() {
        let mut val = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        match a.as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                return Ok(());
            }
            "-V" | "--version" => {
                println!("mb3d {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "--list-cards" => {
                #[cfg(feature = "gpu")]
                for (i, n) in mb3d::gpu::card_names().iter().enumerate() {
                    println!("{} {n}", i + 1);
                }
                return Ok(());
            }
            "--list-formulas" => {
                for n in Formula::all_names() {
                    let f = Formula::default_for(n).unwrap();
                    let opts: Vec<String> =
                        f.options().iter().map(|(k, v)| format!("{k} = {v}")).collect();
                    println!("{n:16} {}", opts.join(", "));
                }
                return Ok(());
            }
            "-f" | "--formula" => formula = Some(val(&a)?),
            "-W" | "--width" => overrides.push(format!("width = {}", val(&a)?)),
            "-H" | "--height" => overrides.push(format!("height = {}", val(&a)?)),
            "-i" | "--iterations" => overrides.push(format!("iterations = {}", val(&a)?)),
            "-t" | "--threads" => overrides.push(format!("threads = {}", val(&a)?)),
            "-s" | "--set" => overrides.push(val(&a)?),
            "-o" | "--output" => output = val(&a)?,
            "--depth" => depth = Some(val(&a)?),
            "--transparent" => transparent = true,
            "--denoise" => denoise = val(&a)?.trim().parse::<f32>().map_err(|_| "--denoise needs a strength (e.g. 4)".to_string())?.clamp(0.0, 255.0),
            "--bits" => {
                bits16 = match val(&a)?.trim() {
                    "8" => false,
                    "16" => true,
                    _ => return Err("--bits is 8 or 16".into()),
                }
            }
            "--formulas" => mb3d::formulas::add_formula_dir(val(&a)?.into()),
            "--maps" => mb3d::maps::add_map_dir(val(&a)?.into()),
            "--auto-color" => auto_color = true,
            "--aa" => aa = val(&a)?.parse::<usize>().map_err(|_| "bad --aa value".to_string())?.clamp(1, 8),
            "--scale" => scale = Some(val(&a)?.parse::<f64>().map_err(|_| "bad --scale value".to_string())?),
            "--stats" => stats = true,
            "--gpu" => use_gpu(true),
            "--cpu" => use_gpu(false),
            "--card" => {
                use_gpu(true);
                #[cfg(feature = "gpu")]
                mb3d::gpu::set_auto(false);
            }
            "--save-scene" => save_scene = Some(val(&a)?),
            "--save-text" => save_text = Some(val(&a)?),
            "--save-m3p" => save_m3p = Some(val(&a)?),
            "--render" => render_too = true,
            "--stereo-pair" => stereo_pair = Some(mb3d::render::StereoLayout::parse(&val(&a)?)?),
            "--tiles" => overrides.push(format!("tiles = {}", val(&a)?)),
            "--tile" => overrides.push(format!("tile = {}", val(&a)?)),
            "--swarm" => swarm = Some(val(&a)?),
            "-q" | "--quiet" => quiet = true,
            s if resume_option(s) => {}
            s if s.starts_with('-') => return Err(unknown_option(s, USAGE, "mb3d --help")),
            s => scene_file = Some(s.to_string()),
        }
    }
    args_read();

    let is_m3p = scene_file
        .as_deref()
        .map(|f| {
            let l = f.to_ascii_lowercase();
            l.ends_with(".m3p")
                || l.ends_with(".m3i")
                || std::fs::read(f).map(|d| String::from_utf8_lossy(&d).contains("Mandelbulb3Dv")).unwrap_or(false)
        })
        .unwrap_or(false);
    // a Mandelbulber settings file: what it shares with MB3D
    let is_fract = scene_file
        .as_deref()
        .map(|f| mb3d::mandelbulber::is_fract(f, &std::fs::read_to_string(f).unwrap_or_default()))
        .unwrap_or(false);
    if (is_m3p || is_fract) && formula.is_some() {
        return Err(usage_err("-f/--formula is for presets and scene files (not for MB3D or Mandelbulber parameters: use --set)"));
    }
    let raw_copy = is_m3p && overrides.is_empty() && scale.is_none();
    if raw_copy && (save_text.is_some() || save_m3p.is_some()) {
        let path = scene_file.clone().unwrap();
        let (raw, title) = mb3d::m3p::read_raw(std::path::Path::new(&path)).map_err(input_err)?;
        let title = title.unwrap_or_else(|| {
            std::path::Path::new(&path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
        });
        save_params(&raw, &title, save_m3p.as_deref(), save_text.as_deref(), quiet)?;
        if !render_too {
            return Ok(());
        }
    }
    let mut scene = if is_fract {
        let path = scene_file.clone().unwrap();
        let text = std::fs::read_to_string(&path).map_err(|e| input_err(format!("{path}: {e}")))?;
        let im = mb3d::mandelbulber::import(&text).map_err(|e| input_err(format!("{path}: {e}")))?;
        if !quiet {
            mb3d::elog!("loaded {path} ({}x{})", im.scene.width, im.scene.height);
            for n in &im.notes {
                mb3d::elog!("  note: {n}");
            }
        }
        let mut s = im.scene;
        if let Some(f) = scale {
            s.scale_image(f);
        }
        s.apply(&overrides.join("\n")).map_err(input_err)?
    } else if is_m3p {
        let path = scene_file.clone().unwrap();
        let m = mb3d::m3p::load(std::path::Path::new(&path)).map_err(input_err)?;
        if !quiet {
            mb3d::elog!(
                "loaded {path} (MB3D parameter version {}, {}x{})",
                m.mand_id, m.scene.width, m.scene.height
            );
            for w in &m.warnings {
                mb3d::elog!("  note: {w}");
            }
        }
        let mut s = m.scene;
        if let Some(f) = scale {
            s.scale_image(f);
        }
        s.apply(&overrides.join("\n")).map_err(input_err)?
    } else {
        // file (or preset) text + command line overrides, which are inserted
        // in front of the first [section]
        let mut text = match (&scene_file, &formula) {
            (Some(f), _) => {
                mb3d::formulas::note_scene_file(std::path::Path::new(f));
                std::fs::read_to_string(f).map_err(|e| input_err(format!("{f}: {e}")))?
            }
            (None, f) => Scene::preset(f.as_deref().unwrap_or("Integer Power")).map_err(input_err)?.to_text(),
        };
        if scene_file.is_some() {
            if let Some(f) = &formula {
                if let Some(i) = text.find("[formula]") {
                    text.truncate(i);
                }
                text.push_str(&format!("[formula]\nname = {f}\n"));
            }
        }
        let idx = if text.starts_with('[') { 0 } else { text.find("\n[").map(|i| i + 1).unwrap_or(text.len()) };
        text.insert_str(idx, &format!("{}\n", overrides.join("\n")));
        let mut s = Scene::parse(&text).map_err(input_err)?;
        if let Some(f) = scale {
            s.scale_image(f);
        }
        s
    };
    if let Some(f) = &save_scene {
        std::fs::write(f, scene.to_text()).map_err(|e| output_err(&f, e))?;
        if !quiet {
            mb3d::elog!("  wrote scene {f}");
        }
        if !render_too && save_text.is_none() && save_m3p.is_none() {
            return Ok(());
        }
    }
    if !raw_copy && (save_text.is_some() || save_m3p.is_some()) {
        // a scene: encode it as MB3D parameters
        let raw = mb3d::m3p::write(&scene);
        let title = scene_file
            .as_deref()
            .and_then(|p| std::path::Path::new(p).file_stem().map(|s| s.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "mb3d-rs".into());
        save_params(&raw, &title, save_m3p.as_deref(), save_text.as_deref(), quiet)?;
        if !render_too {
            return Ok(());
        }
    }
    if aa > 1 {
        scene.scale_image(aa as f64);
    }
    if !quiet {
        let names: Vec<String> =
            scene.formulas.iter().map(|f| format!("{} x{}", f.formula.name(), f.iterations)).collect();
        mb3d::elog!(
            "rendering {}x{}  formulas: {}  max its: {}",
            scene.width,
            scene.height,
            names.join(" + "),
            scene.iterations
        );
    }
    // the progress only on a terminal (logs and pipes get the results)
    let tty = std::io::IsTerminal::is_terminal(&std::io::stderr());
    let cr = if tty { "\r" } else { "" };
    let progress = |done: usize, total: usize| {
        if !quiet && tty && (done % 8 == 0 || done == total) {
            eprint!("\r  {:5.1}%", 100.0 * done as f64 / total as f64);
            let _ = std::io::stderr().flush();
        }
    };
    let exr = output.to_ascii_lowercase().ends_with(".exr");
    if exr && (stereo_pair.is_some() || scene.tiling.is_some_and(|t| t.pos.is_some()) || transparent || bits16 || denoise > 0.0) {
        return Err(usage_err("OpenEXR output is for whole pictures (not with --stereo-pair, a single tile, --transparent, --bits or --denoise)"));
    }
    if bits16 && (stereo_pair.is_some() || scene.tiling.is_some()) {
        return Err(usage_err("--bits 16 is for single pictures (not with --stereo-pair or --tiles)"));
    }
    if transparent && (bits16 || stereo_pair.is_some()) {
        return Err(usage_err("--transparent writes 8 bit pictures (not with --bits 16 or --stereo-pair)"));
    }
    if transparent && output != "-" && !output.to_ascii_lowercase().ends_with(".png") {
        return Err(usage_err("--transparent writes PNG files: give an output file ending in .png"));
    }
    if bits16 && denoise > 0.0 {
        return Err(usage_err("--denoise filters 8 bit pictures (not with --bits 16)"));
    }
    if bits16 && output != "-" && !output.to_ascii_lowercase().ends_with(".png") {
        return Err(usage_err("--bits 16 writes PNG files: give an output file ending in .png"));
    }
    if let Some(layout) = stereo_pair {
        if scene.tiling.is_some() {
            return Err(usage_err("--stereo-pair does not work with tiles"));
        }
        if depth.is_some() || stats {
            return Err(usage_err("--stereo-pair writes no depth image or statistics (not with --depth or --stats)"));
        }
        if auto_color {
            let (_, g) = mb3d::render::calculate(&scene, &|_, _| {})?;
            mb3d::render::auto_color_range(&mut scene, &g);
        }
        let mut eyes = Vec::new();
        for (mode, name) in [(4u8, "left"), (3u8, "right")] {
            let mut s = scene.clone();
            s.stereo_mode = mode;
            let r = mb3d::render(&s, &progress)?;
            if !quiet {
                mb3d::elog!("{cr}  {name} eye: calc {:.2}s, paint {:.2}s", r.calc_seconds, r.paint_seconds);
            }
            eyes.push(if aa > 1 { mb3d::render::downsample(&r.rgb, r.width, r.height, aa) } else { (r.rgb, r.width, r.height) });
        }
        let (w, h) = (eyes[0].1, eyes[0].2);
        let (rgb, ow, oh) = mb3d::render::compose_stereo(&eyes[0].0, &eyes[1].0, w, h, layout);
        let rgb = denoised(rgb, ow, oh, denoise);
        write_png(&output, &scene, ow, oh, &rgb)?;
    } else if let Some(tl) = scene.tiling {
        if let Some(dir) = &swarm {
            // the picture in tiles with the swarm, put together here
            if tl.pos.is_some() {
                return Err(usage_err("--swarm renders all tiles; --tile is for one tile by hand"));
            }
            if auto_color || tl.downscale > 1 {
                return Err(usage_err("--swarm does not work with --auto-color or tile_downscale"));
            }
            let ropts = mb3d::swarm::RunOptions { threads: scene.threads, quiet, resume: resume_policy(), ..Default::default() };
            let report = |st: &str| {
                if !quiet {
                    mb3d::elog!("  {st}");
                }
            };
            // (the tiles' buffers are put together here, and the whole
            // picture painted: its memory, less the main calculation's)
            if !quiet {
                if let Some((need, free)) = mb3d::render::memory_shortfall(mb3d::render::MemoryUse { march: false, ..mb3d::render::MemoryUse::of(&scene) }) {
                    mb3d::elog!("  note: the {} x {} picture put together from the swarm's tiles needs about {} of memory, this computer has {} free: the painting may swap (--tiles without --swarm holds only the painted picture)", scene.width, scene.height, mb3d::render::gigabytes(need), mb3d::render::gigabytes(free));
                }
            }
            let full = mb3d::swarm::run_tiles(std::path::Path::new(dir), &scene, tl.cols, tl.rows, &ropts, &report, None)?;
            let mut fs = scene.clone();
            fs.tiling = None;
            let p = mb3d::calc::CalcParams::new(&fs)?;
            report("all tiles done, painting the picture");
            let (fw, fh) = (fs.width as usize, fs.height as usize);
            // OpenEXR paints its own colours (floating point)
            let rgb = if exr { Vec::new() } else { mb3d::render::paint(&fs, &p, &full) };
            if stats {
                print_stats(&mb3d::RenderResult { width: fw, height: fh, gbuffer: full.clone(), rgb: Vec::new(), calc_seconds: 0.0, paint_seconds: 0.0 });
            }
            if exr {
                write_out(&output, &mb3d::exr::encode(&mb3d::exr::layers(&fs, &p, &full, fw, fh, aa)))?;
            } else if transparent {
                write_transparent(&output, &rgb, &full, fw, fh, aa, denoise)?;
            } else {
                let (rgb, w, h) = if aa > 1 { mb3d::render::downsample(&rgb, fw, fh, aa) } else { (rgb, fw, fh) };
                let rgb = denoised(rgb, w, h, denoise);
                write_png(&output, &fs, w, h, &rgb)?;
            }
            if let Some(d) = depth {
                write_depth(&d, &full, fw, fh, aa)?;
            }
            if !quiet {
                mb3d::elog!("wrote {output} ({}x{} tiles from the swarm)", tl.cols, tl.rows);
            }
            return Ok(());
        }
        // anti-aliasing of tile renders: --aa and the tile downscale
        let down = aa * tl.downscale.max(1) as usize;
        if tl.downscale > 1 {
            scene.scale_image(tl.downscale as f64);
        }
        if auto_color {
            // colour range from a small preview of the whole image
            let mut pv = scene.clone();
            pv.tiling = None;
            pv.scale_image((320.0 / pv.width as f64).min(1.0));
            let (_, g) = mb3d::render::calculate(&pv, &|_, _| {})?;
            mb3d::render::auto_color_range(&mut scene, &g);
        }
        if !quiet {
            match tl.pos {
                Some((c, r)) => mb3d::elog!("  tile {}, {} of {}x{}", c + 1, r + 1, tl.cols, tl.rows),
                None => mb3d::elog!("  {}x{} tiles", tl.cols, tl.rows),
            }
        }
        // (the time left from the tiles' times: they differ, as rows do)
        let tiles = std::cell::RefCell::new((ItemsLeft::default(), Instant::now()));
        let tile_progress = |done: usize, total: usize, t: [i32; 4]| {
            let (items, last) = &mut *tiles.borrow_mut();
            items.done(last.elapsed().as_secs_f64());
            *last = Instant::now();
            if !quiet {
                let left = items.per_item().filter(|_| done < total).map(|p| format!(" · {}", left_str(p * (total - done) as f64))).unwrap_or_default();
                mb3d::elog!("{cr}  tile {done}/{total} done ({}x{} at {}, {}){left}          ", t[2], t[3], t[0], t[1]);
            }
        };
        let ck = mb3d::render::open_tiles_checkpoint(&scene, &ck_name(&output), resume_policy());
        resumed_note(ck.as_ref(), if tl.pos.is_some() { "rows" } else { "tiles" }, quiet);
        let res = mb3d::render::render_tiled_with(&scene, stats || depth.is_some() || transparent || exr, &progress, &tile_progress, &|| false, ck.as_ref(), resume_policy())?;
        if !quiet {
            mb3d::elog!("  done: calc {:.2}s, paint {:.2}s", res.calc_seconds, res.paint_seconds);
        }
        if let (true, Some(g)) = (stats, &res.gbuffer) {
            print_stats(&mb3d::RenderResult {
                width: res.width,
                height: res.height,
                gbuffer: g.clone(),
                rgb: Vec::new(),
                calc_seconds: 0.0,
                paint_seconds: 0.0,
            });
        }
        if let (true, Some(g)) = (exr, &res.gbuffer) {
            // the whole picture's floating point colours from the tiles' G-buffer
            let mut fs = scene.clone();
            fs.tiling = None;
            let p = mb3d::calc::CalcParams::new(&fs)?;
            write_out(&output, &mb3d::exr::encode(&mb3d::exr::layers(&fs, &p, g, res.width, res.height, down)))?;
        } else if let (true, Some(g)) = (transparent, &res.gbuffer) {
            write_transparent(&output, &res.rgb, g, res.width, res.height, down, denoise)?;
        } else {
            let (rgb, ow, oh) = if down > 1 {
                mb3d::render::downsample(&res.rgb, res.width, res.height, down)
            } else {
                (res.rgb, res.width, res.height)
            };
            let rgb = denoised(rgb, ow, oh, denoise);
            write_png(&output, &scene, ow, oh, &rgb)?;
        }
        if let (Some(d), Some(g)) = (depth, &res.gbuffer) {
            write_depth(&d, g, res.width, res.height, down)?;
        }
        if let Some(ck) = ck {
            ck.finish();
        }
    } else {
        render_single(&mut scene, auto_color, stats, quiet, aa, bits16, denoise, transparent, &output, depth, &progress)?;
    }
    let errs = mb3d::iteration::CUSTOM_ERRORS.load(std::sync::atomic::Ordering::Relaxed);
    if errs > 0 {
        mb3d::elog!("  warning: {errs} custom formula calls failed in the interpreter");
    }
    if mb3d::iteration::CUSTOM_LOOPS.load(std::sync::atomic::Ordering::Relaxed) > 0 {
        mb3d::elog!("  warning: a custom formula never returned with these options (a loop of its does not end; MB3D hangs there): its later calls were skipped");
    }
    if !quiet {
        mb3d::elog!("  wrote {}", if output == "-" { "to the standard output" } else { &output });
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn render_single(
    scene: &mut Scene,
    auto_color: bool,
    stats: bool,
    quiet: bool,
    aa: usize,
    bits16: bool,
    denoise: f32,
    transparent: bool,
    output: &str,
    depth: Option<String>,
    progress: &(dyn Fn(usize, usize) + Sync),
) -> Result<(), String> {
    let cr = if std::io::IsTerminal::is_terminal(&std::io::stderr()) { "\r" } else { "" };
    let t0 = Instant::now();
    if !quiet {
        if let Some((need, free)) = mb3d::render::memory_shortfall(mb3d::render::MemoryUse::of(scene)) {
            mb3d::elog!("  note: a {} x {} picture needs about {} of memory, this computer has {} free: the calculation may swap (--tiles renders it in tiles)", scene.width, scene.height, mb3d::render::gigabytes(need), mb3d::render::gigabytes(free));
        }
    }
    let ck = mb3d::render::open_checkpoint(scene, &ck_name(output), resume_policy());
    resumed_note(ck.as_ref(), "rows", quiet);
    mb3d::render::stage_mark("march");
    let (params, gbuffer) = mb3d::render::calculate_with(scene, progress, &mb3d::render::no_stage, &|| false, 2, None, ck.as_ref())?;
    let t1 = Instant::now();
    mb3d::render::stage_mark("paint");
    if auto_color {
        mb3d::render::auto_color_range(scene, &gbuffer);
        if !quiet {
            mb3d::elog!(
                "{cr}  auto colour range: color_start = {:.1}, color_end = {:.1}",
                scene.lighting.color_start, scene.lighting.color_end
            );
        }
    }
    // 16 bit: the colours before the rounding to 8 bit
    // OpenEXR paints its own colours (floating point) below
    let exr = output.to_ascii_lowercase().ends_with(".exr");
    let (rgb, rgb16) = if bits16 {
        (Vec::new(), Some(mb3d::render::paint16(scene, &params, &gbuffer)))
    } else if exr {
        (Vec::new(), None)
    } else {
        (mb3d::render::paint(scene, &params, &gbuffer), None)
    };
    mb3d::render::stage_times_print();
    let res = mb3d::RenderResult {
        width: scene.width as usize,
        height: scene.height as usize,
        gbuffer,
        rgb,
        calc_seconds: (t1 - t0).as_secs_f64(),
        paint_seconds: t1.elapsed().as_secs_f64(),
    };
    if !quiet {
        mb3d::elog!(
            "{cr}  done: calc {:.2}s, paint {:.2}s, object coverage {:.1}%",
            res.calc_seconds,
            res.paint_seconds,
            res.coverage() * 100.0
        );
        let (avg10, most) = params.its.get();
        if most > 0 {
            mb3d::elog!("  iterations at the surface: average {}.{}, most {most}", avg10 / 10, avg10 % 10);
        }
    }
    #[cfg(feature = "gpu")]
    if !quiet && mb3d::gpu::enabled() {
        mb3d::elog!("  calculated on: {}", mb3d::gpu::last_status());
    }
    if stats {
        print_stats(&res);
        // the DOF focus value (sDOFZsharp) that makes the image centre sharp
        let c = &res.gbuffer[res.height / 2 * res.width + res.width / 2];
        if !c.is_background() {
            let z = (((8388352 - (c.zpos_fine >> 8) as i64) as f64 / params.zc_mul + 1.0).powi(2) - 1.0) / params.zcorr;
            mb3d::elog!("  dof_focus for the image centre: {:.5}", z / res.width as f64);
        }
    }
    if exr {
        let l = mb3d::exr::layers(scene, &params, &res.gbuffer, res.width, res.height, aa);
        write_out(output, &mb3d::exr::encode(&l))?;
    } else if transparent {
        write_transparent(output, &res.rgb, &res.gbuffer, res.width, res.height, aa, denoise)?;
    } else if let Some(rgb16) = rgb16 {
        let (px, ow, oh) = if aa > 1 { mb3d::render::downsample(&rgb16, res.width, res.height, aa) } else { (rgb16, res.width, res.height) };
        write_out(output, &mb3d::png::encode_rgb16(ow, oh, &px))?;
    } else {
        let (rgb, ow, oh) = if aa > 1 {
            mb3d::render::downsample(&res.rgb, res.width, res.height, aa)
        } else {
            (res.rgb.clone(), res.width, res.height)
        };
        let rgb = denoised(rgb, ow, oh, denoise);
        write_png(output, scene, ow, oh, &rgb)?;
    }
    if let Some(d) = depth {
        write_depth(&d, &res.gbuffer, res.width, res.height, aa)?;
    }
    if let Some(ck) = ck {
        ck.finish();
    }
    Ok(())
}

const MCP_USAGE: &str = "\
mb3d mcp - the program's tools for AI assistants (Model Context Protocol)

USAGE:
    mb3d mcp [OPTIONS]               serve the tools (an assistant starts this)
    mb3d mcp --setup                 connect mb3d to Claude's desktop app, and show
                                     the command for Claude Code
    mb3d mcp --remove                take mb3d out of them again

An assistant on this computer starts `mb3d mcp` and talks to it through its
standard input and output: no network. Its tools describe and change
parameter files, render pictures (and show them to the assistant), breed
variations, and tell what the user calculated and did lately in the
desktop program. Files are written only into the output folder (AI in the
data folder); nothing is deleted.

OPTIONS:
        --output <DIR>       Folder for the pictures and files made (default: AI
                             in the data folder)
        --max-pixels <N>     Pictures above N pixels only with the user's agreement
                             (default 8294400 = 3840 x 2160)
        --max-minutes <N>    Stop a calculation after N minutes (default 10)
        --formulas <DIR>     Directory with .m3f formula files (searched before
                             the formula folder of the desktop program's ini)
        --maps <DIR>         Directory with maps (searched before the maps
                             folder of the desktop program's ini)
";

/// `mb3d mcp`: the tools for AI assistants (see mcp.rs).
fn mcp_cmd(argv: &[String]) -> Result<(), String> {
    let mut opt = mb3d::mcp::Options::default();
    // the formula and maps folders the user set in the desktop program, as
    // it searches them: otherwise a map number finds the shipped map of
    // that number, not the user's (issue 40); --formulas and --maps go first
    #[cfg(feature = "gui")]
    {
        use mb3d::app::ini;
        let ini = ini::Ini::load();
        mb3d::formulas::add_formula_dir(ini.dir(ini::DIR_FORMULAS));
        mb3d::maps::add_map_dir(ini.dir(ini::DIR_MAPS));
    }
    let mut it = argv.iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().cloned().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            "-h" | "--help" => {
                println!("{MCP_USAGE}");
                return Ok(());
            }
            "--setup" | "--remove" => {
                let remove = a == "--remove";
                // (this program starts no other programs: Claude Code's
                // command is for the user to run)
                let exe = mb3d::mcp::cli_program()?;
                match mb3d::mcp::claude_desktop(remove, &exe) {
                    Ok(t) => println!("Claude (desktop app): {t}"),
                    Err(e) => println!("Claude (desktop app): {e}"),
                }
                println!();
                let (inst, _) = mb3d::mcp::claude_code_status();
                if !inst && !remove {
                    println!("Claude Code is not installed. To use it, install it {} with:", if cfg!(windows) { "in PowerShell" } else { "in a terminal" });
                    println!("    {}", mb3d::mcp::claude_code_install());
                    println!("and open a new {} window.", if cfg!(windows) { "PowerShell" } else { "terminal" });
                }
                println!("Claude Code: run this command once in {}{}:", if cfg!(windows) { "PowerShell or Command Prompt" } else { "a terminal" }, if remove { " to take mb3d out" } else { "" });
                println!("    {}", mb3d::mcp::claude_code_command(remove, &exe)?);
                if !remove {
                    println!("then start a new Claude Code session and ask, for example: \"Show me a preview of the last picture I rendered in mb3d.\"");
                }
                return Ok(());
            }
            "--output" => opt.output = val()?.into(),
            "--max-pixels" => opt.max_pixels = val()?.parse().map_err(|_| "bad --max-pixels value".to_string())?,
            "--max-minutes" => opt.max_secs = val()?.parse::<u64>().map_err(|_| "bad --max-minutes value".to_string())? * 60,
            "--formulas" => mb3d::formulas::add_formula_dir(val()?.into()),
            "--maps" => mb3d::maps::add_map_dir(val()?.into()),
            s => return Err(unknown_option(s, MCP_USAGE, "mb3d mcp --help")),
        }
    }
    args_read();
    mb3d::mcp::serve(opt)
}

const SERVE_USAGE: &str = "\
mb3d serve - the engine for programs in other languages (experimental)

USAGE:
    mb3d serve [OPTIONS]

A program starts `mb3d serve` and talks to it through its standard input and
output: a request per line as JSON, an answer per line (docs/API.md). The
process keeps the scenes, the graphics card and the compiled formulas between
requests. Nothing listens on the network.

OPTIONS:
        --cpu                Calculate on the processor only
        --formulas <DIR>     A further folder with formula files (.m3f)
        --maps <DIR>         A further folder with map pictures
    -h, --help               This help";

/// `mb3d serve`: the engine for other programs (see serve.rs).
fn serve_cmd(argv: &[String]) -> Result<(), String> {
    let mut it = argv.iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().cloned().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            "-h" | "--help" => {
                println!("{SERVE_USAGE}");
                return Ok(());
            }
            "--cpu" => use_gpu(false),
            "--gpu" => use_gpu(true),
            "--formulas" => mb3d::formulas::add_formula_dir(val()?.into()),
            "--maps" => mb3d::maps::add_map_dir(val()?.into()),
            s => return Err(unknown_option(s, SERVE_USAGE, "mb3d serve --help")),
        }
    }
    args_read();
    mb3d::serve::serve()
}

/// `mb3d resume`: the unfinished renders kept for continuing.
fn resume_cmd(args: &[String]) -> Result<(), String> {
    let mut clear: Option<Option<String>> = None;
    let mut it = args.iter().peekable();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-h" | "--help" => {
                print!("{RESUME_USAGE}");
                return Ok(());
            }
            "--clear" => clear = Some(it.next_if(|v| !v.starts_with('-')).cloned()),
            "--m3i" => {
                let key = it.next().ok_or("--m3i needs the render's KEY and the FILE to write")?.clone();
                let file = it.next().ok_or("--m3i needs the FILE to write")?.clone();
                let e = mb3d::checkpoint::list().into_iter().find(|e| e.key() == key).ok_or_else(|| format!("no unfinished render {key} (mb3d resume lists them)"))?;
                mb3d::checkpoint::export_m3i(&e, std::path::Path::new(&file))?;
                mb3d::elog!("wrote {file}: {}", e.summary());
                return Ok(());
            }
            s => return Err(unknown_option(s, RESUME_USAGE, "mb3d resume --help")),
        }
    }
    let list = mb3d::checkpoint::list();
    if let Some(which) = clear {
        let mut n = 0;
        for e in list.iter().filter(|e| which.as_ref().is_none_or(|k| e.key() == *k)) {
            if mb3d::checkpoint::remove(e) {
                n += 1;
            } else if e.busy {
                mb3d::elog!("  {} is being rendered right now: kept", e.key());
            }
        }
        mb3d::elog!("deleted {n} unfinished render(s)");
        return Ok(());
    }
    if list.is_empty() {
        println!("no unfinished renders (in {})", mb3d::checkpoint::folder().display());
        return Ok(());
    }
    let total: u64 = list.iter().map(|e| e.bytes).sum();
    for e in &list {
        let g = |k: &str| e.info.get(k).map(String::as_str).unwrap_or("");
        println!(
            "{}  {:<28} {}  {}{}  {:.1} MB",
            e.key(),
            g("name"),
            e.size_text(),
            e.summary(),
            if e.busy { " (running)" } else { "" },
            e.bytes as f64 / 1e6
        );
    }
    println!("{} unfinished render(s), {:.1} MB in {}", list.len(), total as f64 / 1e6, mb3d::checkpoint::folder().display());
    println!("Running the same render again continues it; mb3d resume --clear [KEY] deletes them.");
    Ok(())
}

const RESUME_USAGE: &str = "\
mb3d resume - the unfinished renders kept for continuing

USAGE:
    mb3d resume                 List them
    mb3d resume --clear [KEY]   Delete them (or the one of KEY)
    mb3d resume --m3i KEY FILE  Write the picture of the render KEY as it is now (the
                                rows not done as background) as a .m3i file; also the
                                data.bin of an earlier version

OPTIONS:
        --clear              Delete the unfinished renders (with a KEY of the list:
                             only that one)
    -h, --help               This help

A render that is stopped, killed or crashes keeps what it calculated in a
checkpoint (in the cache folder); running the same render again (the same
parameters and options, the same program version) continues it.  The
files are flushed to the disk every 5 minutes (MB3D_AUTOSAVE_SECS).
Checkpoints older than 30 days go, and the oldest when all of them take more
than 50 GB (MB3D_RESUME_MAX_GB).  --fresh starts a render again, --no-resume
keeps no checkpoint.
";

/// `--transparent`: the picture with a transparent background (an RGBA
/// PNG, see `frames::rgba_of`), reduced by `aa`; the noise filter works on
/// its colours.
fn write_transparent(output: &str, rgb: &[u8], g: &[mb3d::gbuffer::SiLight], w: usize, h: usize, aa: usize, sigma: f32) -> Result<(), String> {
    let (mut rgba, ow, oh) = mb3d::frames::rgba_of(rgb, g, w, h, aa);
    if sigma > 0.0 {
        let rgb: Vec<u8> = rgba.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
        for (d, s) in rgba.chunks_mut(4).zip(denoised(rgb, ow, oh, sigma).chunks(3)) {
            d[..3].copy_from_slice(s);
        }
    }
    write_out(output, &mb3d::png::encode_rgba(ow, oh, &rgba))
}

/// `--denoise-ai`: whether Intel Open Image Denoise can be loaded.
fn ai_denoise_check() -> Result<(), String> {
    #[cfg(feature = "oidn")]
    return match mb3d::oidn::unavailable_reason() {
        None => Ok(()),
        Some(e) => Err(usage_err(&format!("--denoise-ai: {e}"))),
    };
    #[cfg(not(feature = "oidn"))]
    Err(usage_err("--denoise-ai: this program was built without Intel Open Image Denoise"))
}

/// `--denoise-ai`: the picture through Intel Open Image Denoise.
fn ai_denoised(img: &mb3d::mc::McImage, sc: &mb3d::scene::Scene) -> Result<Vec<u8>, String> {
    #[cfg(feature = "oidn")]
    return mb3d::oidn::denoised_mc_picture(img, &sc.mc, sc.lighting.gamma);
    #[cfg(not(feature = "oidn"))]
    {
        let _ = (img, sc);
        Err("built without Intel Open Image Denoise".into())
    }
}

/// `--denoise`: the DCT noise filter (GIMP's "Denoise DCT") with this
/// strength, 0 = off.
fn denoised(rgb: Vec<u8>, w: usize, h: usize, sigma: f32) -> Vec<u8> {
    if sigma <= 0.0 {
        return rgb;
    }
    mb3d::denoise::dct_denoise(&rgb, w, h, sigma, std::thread::available_parallelism().map_or(4, |n| n.get()))
}

/// The depth image of the G-buffer `w` x `h`, reduced by `n` to the size
/// of the picture.
fn write_depth(path: &str, g: &[mb3d::gbuffer::SiLight], w: usize, h: usize, n: usize) -> Result<(), String> {
    let (z, w, h) = mb3d::frames::depth_of(g, w, h, n);
    mb3d::png::write_gray16(path, w, h, &z).map_err(|e| output_err(path, e))
}

fn print_stats(res: &mb3d::RenderResult) {
    let hits: Vec<&mb3d::gbuffer::SiLight> =
        res.gbuffer.iter().filter(|s| !s.is_background()).collect();
    if hits.is_empty() {
        mb3d::elog!("  no object pixels");
        return;
    }
    let pct = |mut v: Vec<u32>| -> String {
        v.sort_unstable();
        let q = |f: f64| v[((v.len() - 1) as f64 * f) as usize];
        format!("min {} p10 {} p50 {} p90 {} max {}", q(0.0), q(0.1), q(0.5), q(0.9), q(1.0))
    };
    mb3d::elog!("  si_gradient: {}", pct(hits.iter().map(|s| s.si_gradient as u32).collect()));
    mb3d::elog!("  otrap:       {}", pct(hits.iter().map(|s| s.otrap as u32).collect()));
    mb3d::elog!("  zpos:        {}", pct(hits.iter().map(|s| s.zpos()).collect()));
    mb3d::elog!("  de steps:    {}", pct(res.gbuffer.iter().map(|s| (s.shadow & 0x3FF) as u32).collect()));
    mb3d::elog!("  amb shadow:  {}", pct(hits.iter().map(|s| s.amb_shadow as u32).collect()));
    let lit: Vec<String> = (0..6)
        .map(|i| {
            let n = hits.iter().filter(|s| s.shadow & (0x400 << i) != 0).count();
            format!("{:.0}%", 100.0 * n as f64 / hits.len() as f64)
        })
        .collect();
    mb3d::elog!("  shadow bits: {} (lights 1-6, or soft value bits)", lit.join(" "));
}

// ---------------------------------------------------------------------------
// mb3d animate

const ANIMATE_USAGE: &str = "\
mb3d animate - render the frames of an animation (MB3D's animation maker)

USAGE:
    mb3d animate ANIMATION [OPTIONS]            a .m3k animation (text) or MB3D .m3a file
    mb3d animate KEYFRAME KEYFRAME... [OPTIONS] keyframes from parameter files (.m3p, .m3s,
                                                text parameters), in this order

Frames are written as <output>/<name><index>.<format> with a 6 digit index,
like MB3D (e.g. frames/flight000001.png).

OPTIONS:
    -o, --output <DIR>       Output folder (default: the animation's, else the current folder)
        --name <NAME>        Project name = file name prefix (default: name of the animation)
        --format <F>         png (default), bmp, or m3p: a parameter file per frame (to
                             render the frames elsewhere, e.g. with mb3d batch)
    -W, --width <N>          Frame width   (default: the animation's / first keyframe's)
    -H, --height <N>         Frame height
        --aa <N>             Calculate frames N times larger and reduce them
                             (MB3D's image scale, anti-aliasing)
        --frames <N>         Sub-frames from each keyframe to the next (keyframe files;
                             with an animation file: for all keyframes)
        --linear             Linear interpolation (default: MB3D's quadratic bezier)
        --bezier             Quadratic bezier interpolation
        --catmull-rom        Catmull-Rom interpolation: smooth and through every keyframe
                             (not in MB3D; its animation files read it as bezier)
        --loop               Loop: after the last keyframe the first follows again
        --no-loop
        --orbit <STEPS>      A turntable from one keyframe file: the camera goes once around
                             the middle of the view in STEPS keyframes (8 is smooth), with
                             --frames between them, as a Catmull-Rom loop; with
                             --duration (a 360 degree orbit) it turns around the middle,
                             or around the surface the view's middle shows when the
                             middle lies in the empty space before it
        --orbit-axis <AXIS>  The axis of --orbit: yaw (left to right, the default),
                             pitch (over the top), roll (the picture spins), all (the
                             three at once, a tumble: 12 or more steps), or the
                             fractal's x, y or z
        --fly                A fly-through from one keyframe file: the camera flies on
                             into the fractal, steering through its gaps, the zoom
                             following the distance to it, until --duration is flown
                             or no way ahead is left (keyframes every half second, a
                             Catmull-Rom animation)
        --duration <SECONDS> The length of --orbit (one whole turn) or --fly at --fps
                             frames a second (default 25), instead of --frames; for
                             --fly 0 flies until the view shows only sky or only
                             fractal (at most 2 minutes)
        --vr                 A 360 degree VR animation: every frame a spherical
                             panorama (without --height half the width high, 2:1);
                             with --stereo pair the video gets the eyes one above
                             the other (<name>VR000001 frames) and the ffmpeg command
                             marks the MP4 for VR players (mb3d vr360)
        --motion-blur <N>[,<SHUTTER>]
                             Motion blur: each frame the average of N pictures within the
                             shutter time (a part of the time to the next frame, default
                             0.5); N times the rendering time
        --start-index <N>    File index of the first frame (default 1)
        --index-step <N>     Increment of the file index (default 1)
        --from <INDEX>       Render only frames from this file index ...
        --to <INDEX>         ... up to this file index
        --frame <INDEX>      Render only this frame
        --every <N>          Render only every N-th frame (quick preview)
        --scale <F>          Render the frames F times the size (e.g. 0.25 for a preview)
        --skip-existing      Keep frames that exist already; continues an interrupted
                             render, and lets several processes share the work
        --overwrite          Render all frames again (default unless the animation says no)
        --depth              Also write depth images (ZBuf <name><index>.png)
        --transparent        PNG frames with a transparent background
        --video <FILE.avi>   Also join the frames into a video: Motion JPEG in an AVI
                             file (plays in VLC and mpv, opens in video editors; big
                             files). The frames are kept. For a small MP4 the end of
                             the output shows the ffmpeg command to run yourself.
        --fps <N>            Frames per second of the video and of the ffmpeg
                             command (default 25)
        --stereo <MODE>      pair: a right and a left eye image per frame
                             (<name>Right000001, <name>Left000001), very_left: only
                             the 'very left' images, off (as MB3D's animation maker)
    -s, --set <KEY=VALUE>    Change a scene key in every keyframe (may be repeated)
        --save <FILE>        Save the animation: .m3k (text) or .m3a (MB3D); with
                             keyframe files only the file is written unless --render
        --render             Render too when saving
        --list               Print the frames (file index, keyframe, sub-frame) and exit
    -t, --threads <N>        Number of threads (default: all cores)
    -q, --quiet              No progress output
        --cpu                Calculate on the CPU only
        --card               Calculate on the graphics card only (as mb3d render --card)
        --fresh              Start the frame under way again (a stopped animation
                             continues in the middle of its frame; mb3d resume)
        --no-resume          Keep no checkpoint of the frame under way
        --swarm <DIR>        Render the frames with the swarm: the instances that watch
                             this shared folder (mb3d swarm --help); the frames of the
                             --from/--to/--frame/--every selection
        --formulas <DIR>     Directory with .m3f formula files
        --maps <DIR>         Directory with maps and background pictures
";

fn animate(argv: &[String]) -> Result<(), String> {
    use mb3d::anim::{Animation, Interpolation, Keyframe, OutputFormat};
    let mut files: Vec<String> = Vec::new();
    let mut overrides: Vec<String> = Vec::new();
    let mut run = mb3d::frames::FrameRun::default();
    let (mut output, mut name, mut format): (Option<String>, Option<String>, Option<String>) = (None, None, None);
    let (mut width, mut height, mut aa, mut frames): (Option<i32>, Option<i32>, Option<u32>, Option<u32>) = (None, None, None, None);
    let (mut ipol, mut looped): (Option<Interpolation>, Option<bool>) = (None, None);
    let (mut start_index, mut index_step): (Option<i64>, Option<i64>) = (None, None);
    let mut overwrite: Option<bool> = None;
    let mut stereo: Option<u32> = None;
    let (mut depth, mut list, mut render_too, mut quiet) = (false, false, false, false);
    let mut save: Option<String> = None;
    let mut transparent = false;
    let mut swarm: Option<String> = None;
    let (mut video, mut fps): (Option<std::path::PathBuf>, f64) = (None, 25.0);
    let (mut orbit, mut blur): (Option<usize>, Option<(u32, Option<f32>)>) = (None, None);
    let (mut fly, mut duration): (bool, Option<f64>) = (false, None);
    let mut vr = false;
    let mut orbit_axis: Option<mb3d::autopilot::OrbitAxis> = None;
    let mut args = argv.iter();
    let num = |a: &str, v: Option<&String>| -> Result<i64, String> {
        v.ok_or_else(|| format!("{a} needs a value"))?.trim().parse::<i64>().map_err(|_| format!("bad value for {a}"))
    };
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => {
                print!("{ANIMATE_USAGE}");
                return Ok(());
            }
            "-o" | "--output" => output = Some(args.next().ok_or("--output needs a value")?.clone()),
            "--name" => name = Some(args.next().ok_or("--name needs a value")?.clone()),
            "--format" => format = Some(args.next().ok_or("--format needs a value")?.clone()),
            "-W" | "--width" => width = Some(num(a, args.next())?.clamp(1, 65535) as i32),
            "-H" | "--height" => height = Some(num(a, args.next())?.clamp(1, 65535) as i32),
            "--aa" => aa = Some(num(a, args.next())?.clamp(1, 16) as u32),
            "--frames" => frames = Some(num(a, args.next())?.clamp(0, 1_000_000) as u32),
            "--stereo" => {
                stereo = Some(match args.next().ok_or("--stereo needs a value")?.to_ascii_lowercase().as_str() {
                    "pair" | "on" | "yes" => 0x40,
                    "very_left" | "very-left" => 0xC0,
                    "off" | "no" => 0,
                    v => return Err(format!("bad --stereo value '{v}' (pair, very_left, off)")),
                })
            }
            "--linear" => ipol = Some(Interpolation::Linear),
            "--bezier" => ipol = Some(Interpolation::Bezier),
            "--catmull-rom" => ipol = Some(Interpolation::CatmullRom),
            "--loop" => looped = Some(true),
            "--orbit" => orbit = Some(num(a, args.next())?.clamp(3, 360) as usize),
            "--fly" => fly = true,
            "--vr" | "--vr360" => vr = true,
            "--orbit-axis" => orbit_axis = Some(mb3d::autopilot::OrbitAxis::parse(args.next().ok_or("--orbit-axis needs a value")?)?),
            "--duration" => {
                duration = Some(
                    args.next()
                        .ok_or("--duration needs a value")?
                        .trim()
                        .replace(',', ".")
                        .parse::<f64>()
                        .ok()
                        .filter(|d| *d >= 0.0 && *d <= 36_000.0)
                        .ok_or("--duration needs seconds (e.g. 10; 0 with --fly: until the view is only sky or fractal)")?,
                )
            }
            "--motion-blur" => {
                let v = args.next().ok_or("--motion-blur needs a value (samples[,shutter], e.g. 8,0.5)")?;
                let (n, sh) = match v.split_once(',') {
                    Some((n, s)) => (n, Some(s.trim().parse::<f32>().map_err(|_| "bad shutter of --motion-blur (0 to 1)")?.clamp(0.0, 1.0))),
                    None => (v.as_str(), None),
                };
                blur = Some((n.trim().parse::<u32>().map_err(|_| "bad samples of --motion-blur")?.clamp(1, 31), sh));
            }
            "--no-loop" => looped = Some(false),
            "--start-index" => start_index = Some(num(a, args.next())?),
            "--index-step" => index_step = Some(num(a, args.next())?.max(1)),
            "--from" => run.from_index = Some(num(a, args.next())?),
            "--to" => run.to_index = Some(num(a, args.next())?),
            "--frame" => {
                let i = num(a, args.next())?;
                run.from_index = Some(i);
                run.to_index = Some(i);
            }
            "--every" => run.every = num(a, args.next())?.max(1) as usize,
            "--scale" => {
                run.preview = args
                    .next()
                    .ok_or("--scale needs a value")?
                    .parse::<f64>()
                    .ok()
                    .filter(|f| *f > 0.0)
                    .ok_or("bad --scale value")?
            }
            "--skip-existing" => overwrite = Some(false),
            "--overwrite" => overwrite = Some(true),
            "--depth" => depth = true,
            "--transparent" => transparent = true,
            "--video" => video = Some(args.next().ok_or("--video needs a file name")?.into()),
            "--fps" => {
                fps = args.next().ok_or("--fps needs a value")?.trim().replace(',', ".").parse::<f64>().ok().filter(|f| *f > 0.0 && *f <= 1000.0).ok_or("--fps needs a number above 0 (e.g. 25)")?
            }
            "--swarm" => swarm = Some(args.next().ok_or("--swarm needs a folder")?.clone()),
            "-s" | "--set" => overrides.push(args.next().ok_or("--set needs a value")?.clone()),
            "--save" => save = Some(args.next().ok_or("--save needs a value")?.clone()),
            "--render" => render_too = true,
            "--list" => list = true,
            "-t" | "--threads" => run.threads = num(a, args.next())?.max(0) as usize,
            "--cpu" => use_gpu(false),
            "--card" => {
                use_gpu(true);
                #[cfg(feature = "gpu")]
                mb3d::gpu::set_auto(false);
            }
            "-q" | "--quiet" => quiet = true,
            "--formulas" => mb3d::formulas::add_formula_dir(args.next().ok_or("--formulas needs a value")?.into()),
            "--maps" => mb3d::maps::add_map_dir(args.next().ok_or("--maps needs a value")?.into()),
            s if resume_option(s) => {}
            s if s.starts_with('-') => return Err(unknown_option(s, ANIMATE_USAGE, "mb3d animate --help")),
            s => files.push(s.to_string()),
        }
    }
    run.resume = resume_policy();
    if files.is_empty() {
        return Err(format!("no animation or keyframe files given\n\n{ANIMATE_USAGE}"));
    }
    args_read();
    let is_anim = |f: &str| {
        let l = f.to_ascii_lowercase();
        l.ends_with(".m3a") || l.ends_with(".m3k")
    };
    let note = |m: &str| {
        if !quiet {
            mb3d::elog!("  note: {m}");
        }
    };
    let mut previews: Vec<Option<mb3d::animfile::Preview>>;
    let from_file = files.len() == 1 && is_anim(&files[0]);
    let mut anim = if from_file {
        let path = std::path::Path::new(&files[0]);
        let f = mb3d::animfile::load(path).map_err(input_err)?;
        for w in &f.warnings {
            note(w);
        }
        previews = f.previews;
        let mut a = f.anim;
        if !quiet {
            mb3d::elog!("loaded {} ({} keyframes, {} frames)", files[0], a.keyframes.len(), a.frame_count());
        }
        // MB3D's output folder is an absolute Windows path
        let foreign = a.output_folder.contains('\\') || a.output_folder.get(1..2) == Some(":");
        if foreign && !cfg!(windows) && output.is_none() {
            note(&format!("output folder '{}' of the .m3a file is not usable here, using the current folder (see --output)", a.output_folder));
            a.output_folder.clear();
        }
        if let Some(n) = frames {
            for k in a.keyframes.iter_mut() {
                k.frames = n;
            }
        }
        a
    } else {
        if files.iter().any(|f| is_anim(f)) {
            return Err("give either one animation file or keyframe parameter files".into());
        }
        let mut a = Animation { name: "anim".into(), ..Default::default() };
        for f in &files {
            let (s, w) = mb3d::animfile::load_scene(std::path::Path::new(f)).map_err(input_err)?;
            for w in w {
                note(&format!("{f}: {w}"));
            }
            let mut k = Keyframe::new(s, frames.unwrap_or(50));
            k.source = Some(f.clone());
            a.keyframes.push(k);
        }
        let first = a.keyframes[0].scene.clone();
        a.set_size_from(&first);
        previews = vec![None; a.keyframes.len()];
        a
    };
    if let Some(steps) = orbit {
        if from_file || anim.keyframes.len() != 1 {
            return Err("--orbit makes a turntable from one keyframe file".into());
        }
        let k = anim.keyframes.remove(0);
        anim.keyframes = match duration {
            Some(d) if d > 0.0 => mb3d::autopilot::turntable_axis(&k.scene, steps, d, fps, orbit_axis.unwrap_or(mb3d::autopilot::OrbitAxis::Yaw)),
            Some(_) => return Err(usage_err("--duration 0 goes with --fly only")),
            None => match orbit_axis {
                None => mb3d::anim::orbit_keyframes(&k.scene, steps, frames.unwrap_or(25)),
                Some(ax) => mb3d::autopilot::orbit_keyframes_axis(&k.scene, steps, frames.unwrap_or(25), mb3d::autopilot::turntable_pivot(&k.scene), ax),
            },
        };
        previews = vec![None; anim.keyframes.len()];
        looped = looped.or(Some(true));
        ipol = ipol.or(Some(Interpolation::CatmullRom));
    } else if fly {
        if from_file || anim.keyframes.len() != 1 {
            return Err("--fly makes a fly-through from one keyframe file".into());
        }
        let k = anim.keyframes.remove(0);
        let fp = mb3d::autopilot::FlightParams {
            frames: match duration {
                Some(d) if d > 0.0 => (d * fps).round().max(2.0) as usize,
                Some(_) => (120.0 * fps).round() as usize,
                None => frames.map_or(250, |f| f.max(2) as usize),
            },
            keyframe_every: (fps * 0.5).round().max(1.0) as usize,
            until_view: duration == Some(0.0),
            ..Default::default()
        };
        let fl = mb3d::autopilot::fly_through(&k.scene, &fp, &|_, _| {}, &|| false).map_err(input_err)?;
        if fl.end != mb3d::autopilot::FlightEnd::Done && !quiet {
            note(&format!("the flight ended after {} of {} frames: {}", fl.frames, fp.frames, mb3d::autopilot::flight_end_text(fl.end)));
        }
        anim.keyframes = fl.keyframes;
        previews = vec![None; anim.keyframes.len()];
        looped = Some(false);
        ipol = ipol.or(Some(Interpolation::CatmullRom));
    } else if orbit_axis.is_some() {
        return Err(usage_err("--orbit-axis goes with --orbit"));
    } else if duration.is_some() {
        return Err("--duration goes with --orbit or --fly".into());
    }
    if let Some((n, sh)) = blur {
        anim.motion_blur = n;
        if let Some(s) = sh {
            anim.shutter = s;
        }
    }
    if !overrides.is_empty() {
        let text = overrides.join("\n");
        for (i, k) in anim.keyframes.iter_mut().enumerate() {
            k.scene = k.scene.clone().apply(&text).map_err(|e| input_err(format!("keyframe {}: {e}", i + 1)))?;
            if let Some(src) = &mut k.source {
                for o in &overrides {
                    src.push('\u{0}');
                    src.push_str(o);
                }
            }
        }
        previews.iter_mut().for_each(|p| *p = None);
    }
    if let Some(w) = width {
        anim.width = w;
    }
    if let Some(h) = height {
        anim.height = h;
    }
    if vr {
        anim.vr360 = true;
    }
    if anim.vr360 && height.is_none() {
        // an equirectangular picture: twice as wide as high
        anim.height = (anim.width / 2).max(1);
    }
    if let Some(n) = aa {
        anim.scale = n;
    }
    if let Some(i) = ipol {
        anim.interpolation = i;
    }
    if let Some(b) = stereo {
        anim.stereo_bits = b;
    }
    if let Some(l) = looped {
        anim.looped = l;
    }
    if let Some(v) = start_index {
        anim.start_index = v;
    }
    if let Some(v) = index_step {
        anim.index_step = v;
    }
    if let Some(o) = overwrite {
        anim.overwrite = o;
    }
    if depth {
        anim.save_depth = true;
    }
    if let Some(n) = name {
        anim.name = n;
    }
    if let Some(o) = output {
        anim.output_folder = o;
    }
    if let Some(f) = format {
        anim.format = OutputFormat::parse(&f)?;
    }
    if anim.keyframes.len() < 2 && !list && save.is_none() {
        return Err("an animation needs at least 2 keyframes".into());
    }

    if let Some(path) = &save {
        let p = std::path::Path::new(path);
        let m3a = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("m3a"));
        if m3a {
            for (i, pv) in previews.iter_mut().enumerate() {
                if pv.is_none() {
                    *pv = mb3d::frames::keyframe_preview(&anim, i).ok();
                }
            }
        }
        let mut a2 = anim.clone();
        if !m3a {
            // keyframe file references relative to the saved file
            if let Some(dir) = p.parent().and_then(|d| std::fs::canonicalize(if d.as_os_str().is_empty() { std::path::Path::new(".") } else { d }).ok()) {
                for k in a2.keyframes.iter_mut() {
                    if let Some(src) = &mut k.source {
                        let (f, rest) = src.split_once('\u{0}').map(|(a, b)| (a.to_string(), format!("\u{0}{b}"))).unwrap_or((src.clone(), String::new()));
                        if let Ok(abs) = std::fs::canonicalize(&f) {
                            let r = abs.strip_prefix(&dir).map(|r| r.to_path_buf()).unwrap_or(abs);
                            *src = format!("{}{rest}", r.to_string_lossy());
                        }
                    }
                }
                if let Ok(abs) = std::fs::canonicalize(if a2.output_folder.is_empty() { "." } else { &a2.output_folder }) {
                    if !a2.output_folder.is_empty() {
                        a2.output_folder = abs.strip_prefix(&dir).map(|r| r.to_path_buf()).unwrap_or(abs).to_string_lossy().into_owned();
                    }
                }
            }
        }
        mb3d::animfile::save(p, &a2, &previews)?;
        if !quiet {
            mb3d::elog!("  wrote {path} ({} keyframes, {} frames)", anim.keyframes.len(), anim.frame_count());
        }
        if !render_too && !list {
            return Ok(());
        }
    }

    let frames_to_do = run.frames(&anim);
    if list {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{} frames, {} keyframes, {}x{}{}", anim.frame_count(), anim.keyframes.len(), anim.width, anim.height,
            if anim.scale > 1 { format!(" (calculated x{})", anim.scale) } else { String::new() });
        for &f in &frames_to_do {
            let p = anim.frame_pos(f).unwrap();
            let k = &anim.keyframes[p.key];
            if writeln!(out, "{:6}  keyframe {:3}  {:4}/{:<4}  {}", anim.file_index(f), p.key + 1, p.sub, k.frames, anim.frame_file(f).display()).is_err() {
                break;
            }
        }
        return Ok(());
    }
    if frames_to_do.is_empty() {
        return Err("no frames to render (check --from/--to/--frame)".into());
    }
    if transparent {
        if anim.format != OutputFormat::Png {
            return Err(usage_err("--transparent needs PNG frames (--format png)"));
        }
        anim.transparent = true;
    }
    // a video of the frames: images, one per frame
    let movie = anim.format != OutputFormat::M3p && (anim.stereo_eyes().len() == 1 || anim.vr360);
    if let Some(v) = &video {
        if anim.format == OutputFormat::M3p {
            return Err(usage_err("--video needs images (--format png, bmp or jpg), not parameter files"));
        }
        if !movie {
            return Err(usage_err("--video makes no stereo videos (render the eyes separately)"));
        }
        if !v.extension().is_some_and(|e| e.eq_ignore_ascii_case("avi")) {
            return Err(usage_err("--video writes an AVI file: give a name ending in .avi (for an MP4, run the ffmpeg command shown at the end)"));
        }
    }
    if !quiet {
        mb3d::elog!(
            "rendering {} of {} frames at {}x{}{} to {}",
            frames_to_do.len(),
            anim.frame_count(),
            anim.width,
            anim.height,
            if anim.scale > 1 { format!(" (x{} anti-aliasing)", anim.scale) } else { String::new() },
            anim.frame_file(frames_to_do[0]).parent().map(|p| p.display().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| ".".into())
        );
    }
    let t0 = Instant::now();
    let (mut done, mut skipped) = (0usize, 0usize);
    let mut items = ItemsLeft::default();
    let tty = std::io::IsTerminal::is_terminal(&std::io::stderr());
    if let Some(dir) = &swarm {
        let opts = mb3d::swarm::RunOptions { threads: run.threads, quiet, resume: resume_policy(), ..Default::default() };
        let files = mb3d::swarm::run_animation(std::path::Path::new(dir), &anim, Some(&frames_to_do), &opts, &|st| {
            if !quiet {
                mb3d::elog!("  {st}");
            }
        })?;
        done = files.len();
    } else {
    // (several at once on a computer with several graphics cards: the time
    // left counts them)
    let at_once = mb3d::frames::frames_at_once(&anim);
    let total = frames_to_do.len();
    let pos = |f: usize| frames_to_do.iter().position(|&x| x == f).unwrap_or(0);
    let label = |f: usize| format!("frame {}/{} ({:06})", pos(f) + 1, total, anim.file_index(f));
    let items_m = std::sync::Mutex::new(std::mem::take(&mut items));
    let started = std::sync::Mutex::new(std::collections::HashMap::<usize, Instant>::new());
    let finished = std::sync::atomic::AtomicUsize::new(0);
    let progress = |f: usize, d: usize, t: usize| {
        if !quiet && tty && (d % 8 == 0 || d == t) {
            let secs = started.locked().entry(f).or_insert_with(Instant::now).elapsed().as_secs_f64();
            let frac = d as f64 / t.max(1) as f64;
            let after = total.saturating_sub(finished.load(std::sync::atomic::Ordering::Relaxed) + at_once).div_ceil(at_once);
            let left = item_left(&items_m.locked(), frac, secs, after).map(|l| format!(" · {}", left_str(l))).unwrap_or_default();
            eprint!("\r  {} {:5.1}%{left}          ", label(f), 100.0 * frac);
            let _ = std::io::stderr().flush();
        }
    };
    let mut failed = None;
    mb3d::frames::render_frames(&anim, &frames_to_do, &run, &|| {}, &progress, &|| false, &mut |f, r| {
        let after = total - finished.fetch_add(1, std::sync::atomic::Ordering::Relaxed) - 1;
        match r {
            Ok(mb3d::frames::FrameResult::Written { path, seconds, continued }) => {
                done += 1;
                let mut items = items_m.locked();
                items.done(seconds);
                if !quiet {
                    let left = items.per_item().filter(|_| after > 0).map(|p| format!("  · {}", left_str(p * after.div_ceil(at_once) as f64))).unwrap_or_default();
                    let cr = if tty { "\r" } else { "" };
                    mb3d::elog!("{cr}  {} {:.1}s  {}{left}          ", label(f), seconds, path.display());
                    if let Some(c) = continued {
                        mb3d::elog!("      {c} (--fresh starts again)");
                    }
                }
                true
            }
            Ok(mb3d::frames::FrameResult::Skipped { path, why }) => {
                skipped += 1;
                if !quiet {
                    let w = if why == mb3d::frames::Skip::Busy { "being rendered by another process" } else { "exists" };
                    mb3d::elog!("  {} skipped, {} {w}", label(f), path.display());
                }
                true
            }
            Err(e) => {
                failed = Some(e);
                false
            }
        }
    });
    if let Some(e) = failed {
        return Err(e);
    }
    }
    if !quiet {
        mb3d::elog!("done: {done} frames rendered, {skipped} skipped, {}", fmt_dur(t0.elapsed().as_secs_f64()));
    }
    if movie {
        // the frames of this run that are there, in order
        let files = mb3d::vr::video_frames(&anim, &frames_to_do).map_err(|e| output_err(&anim.output_folder, e))?;
        if let Some(v) = &video {
            let t = Instant::now();
            let tty = std::io::IsTerminal::is_terminal(&std::io::stderr());
            let progress = |d: usize, n: usize| {
                if !quiet && tty {
                    eprint!("\r  video {d}/{n}");
                    let _ = std::io::stderr().flush();
                }
            };
            let n = mb3d::video::frames_to_avi(&files, fps, v, &progress, &|| false).map_err(|e| output_err(&v.to_string_lossy(), e))?;
            if !quiet {
                let cr = if tty { "\r" } else { "" };
                mb3d::elog!("{cr}video: {} ({n} frames at {fps} per second, {})", v.display(), fmt_dur(t.elapsed().as_secs_f64()));
                let stem = v.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let tagged = mb3d::vr::vr_name(&stem, mb3d::vr::anim_stereo(&anim));
                if anim.vr360 && tagged != stem {
                    mb3d::elog!("  (360 players without metadata know it by its name: {tagged}.avi; AVI files have no place for the metadata, the MP4 of the ffmpeg command has)");
                }
            }
        }
        if !quiet && !files.is_empty() {
            let step = if frames_to_do.len() > 1 { anim.file_index(frames_to_do[1]) - anim.file_index(frames_to_do[0]) } else { 1 };
            let folder = files[0].parent().unwrap_or(std::path::Path::new(""));
            let cmd = if anim.vr360 {
                let st = mb3d::vr::anim_stereo(&anim);
                let frames_name = if st == mb3d::vr::Stereo::Mono { anim.name.clone() } else { format!("{}VR", anim.name) };
                let me = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "mb3d".into());
                mb3d::video::ffmpeg_command_vr(folder, &frames_name, &mb3d::vr::vr_name(&anim.name, st), anim.format.extension(), anim.file_index(frames_to_do[0]), step, fps, st, &me)
            } else {
                mb3d::video::ffmpeg_command(folder, &anim.name, anim.format.extension(), anim.file_index(frames_to_do[0]), step, fps, anim.transparent)
            };
            mb3d::elog!("a small video with ffmpeg (run it yourself):\n  {cmd}");
        }
    }
    Ok(())
}

fn fmt_dur(s: f64) -> String {
    let s = s.max(0.0).round() as u64;
    if s >= 3600 {
        format!("{}h{:02}m", s / 3600, (s / 60) % 60)
    } else if s >= 60 {
        format!("{}m{:02}s", s / 60, s % 60)
    } else {
        format!("{s}s")
    }
}

/// A time left in words, as the windows say it: "a few seconds left",
/// "12 s left", "2 min 30 s left", "about 7 min left", "about 1 h 20 min
/// left".
fn left_str(secs: f64) -> String {
    let s = secs.round().max(0.0) as i64;
    match s {
        ..=3 => "a few seconds left".into(),
        4..=59 => format!("{s} s left"),
        60..=239 if s % 60 == 0 => format!("{} min left", s / 60),
        60..=239 => format!("{} min {} s left", s / 60, s % 60),
        240..=3599 => format!("about {} min left", (s + 30) / 60),
        _ => {
            let m = (s + 30) / 60;
            match m % 60 {
                0 => format!("about {} h left", m / 60),
                r => format!("about {} h {r} min left", m / 60),
            }
        }
    }
}

use mb3d::items_left::ItemsLeft;

/// The time left in the running item and `after` more: its progress `f`
/// after `secs` at a steady pace, blended with the finished items' time.
fn item_left(items: &ItemsLeft, f: f64, secs: f64, after: usize) -> Option<f64> {
    let measured = (f >= 0.02 && f < 1.0 && secs >= 1.0).then(|| secs / f);
    items.left(f, secs, measured, after)
}

/// The Monte Carlo passes after the running one until the render's end:
/// `passes` in this run (`done` of them finished), or `rays` per pixel on
/// average, with `rays0` when the run began and `avg` now (None while
/// nothing says, e.g. before a pass told how many rays a pass adds).
fn passes_after(passes: Option<u32>, done: u32, rays: Option<f64>, rays0: f64, avg: f64) -> Option<usize> {
    let by_passes = passes.map(|p| (p.saturating_sub(done) as usize).saturating_sub(1));
    let by_rays = rays.and_then(|r| {
        if avg >= r {
            return Some(0);
        }
        if done == 0 || avg <= rays0 {
            return None;
        }
        let per = (avg - rays0) / done as f64;
        Some((((r - avg) / per).ceil() as usize).saturating_sub(1))
    });
    match (by_passes, by_rays) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

const BATCH_USAGE: &str = "\
mb3d batch - render many parameter files (MB3D's batch rendering)

USAGE:
    mb3d batch FILE_OR_DIR... [OPTIONS]
    mb3d batch --list LISTFILE [OPTIONS]

Inputs are .m3p, .m3i, .m3s or text parameter files; a directory stands for
all parameter files in it. A list file has one parameter file per line,
optionally followed by scene changes separated by '|':
    6 AM - Torii temple.m3p | width = 1920 | height = 1080
Each file is rendered to <name>.png next to it (or in --output). Files that
fail are reported and the batch goes on.

OPTIONS:
        --list <FILE>        Read the files from a list file (may be repeated)
    -o, --output <DIR>       Output folder (default: next to each file)
        --format <F>         png (default), bmp, or m3p (convert to MB3D parameter files)
        --skip-existing      Keep images that exist already: continues an interrupted
                             batch, and lets several processes share a list
    -s, --set <KEY=VALUE>    Change a scene key in every file (may be repeated)
        --scale <F>          Size factor (e.g. 0.25 for previews)
        --aa <N>             Anti-aliasing: render N times larger and reduce
        --depth              Also write <name>_depth.png
        --dry-run            Only list what would be rendered
    -t, --threads <N>        Number of threads (default: all cores)
    -q, --quiet              No progress output
        --fresh              Start the picture under way again (a stopped batch
                             continues in the middle of its picture; mb3d resume)
        --no-resume          Keep no checkpoint of the picture under way
        --swarm <DIR>        Render the files with the swarm: the instances that watch
                             this shared folder (mb3d swarm --help)
        --formulas <DIR>     Directory with .m3f formula files
        --maps <DIR>         Directory with maps and background pictures
";

fn batch(argv: &[String]) -> Result<(), String> {
    use mb3d::batch::{BatchOptions, ItemResult};
    let mut opts = BatchOptions::default();
    let mut inputs: Vec<String> = Vec::new();
    let mut lists: Vec<String> = Vec::new();
    let (mut quiet, mut dry) = (false, false);
    let mut swarm: Option<String> = None;
    let mut args = argv.iter();
    while let Some(a) = args.next() {
        let mut val = || args.next().cloned().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            "--swarm" => swarm = Some(val()?),
            "-h" | "--help" => {
                print!("{BATCH_USAGE}");
                return Ok(());
            }
            "--list" => lists.push(val()?),
            "-o" | "--output" => opts.output_dir = Some(val()?.into()),
            "--format" => opts.format = mb3d::anim::OutputFormat::parse(&val()?)?,
            "--skip-existing" => opts.skip_existing = true,
            "-s" | "--set" => opts.overrides.push(val()?),
            "--scale" => opts.scale = Some(val()?.parse::<f64>().ok().filter(|f| *f > 0.0).ok_or("bad --scale value")?),
            "--aa" => opts.aa = val()?.parse::<usize>().map_err(|_| "bad --aa value".to_string())?.clamp(1, 8),
            "--depth" => opts.depth = true,
            "--dry-run" => dry = true,
            "-t" | "--threads" => opts.threads = val()?.parse::<usize>().map_err(|_| "bad --threads value".to_string())?,
            "-q" | "--quiet" => quiet = true,
            "--formulas" => mb3d::formulas::add_formula_dir(val()?.into()),
            "--maps" => mb3d::maps::add_map_dir(val()?.into()),
            s if resume_option(s) => {}
            s if s.starts_with('-') => return Err(unknown_option(s, BATCH_USAGE, "mb3d batch --help")),
            s => inputs.push(s.to_string()),
        }
    }
    opts.resume = resume_policy();
    let mut items = mb3d::batch::expand_inputs(&inputs)?;
    for l in &lists {
        let text = std::fs::read_to_string(l).map_err(|e| input_err(format!("{l}: {e}")))?;
        let base = std::path::Path::new(l).parent().unwrap_or(std::path::Path::new(""));
        items.extend(mb3d::batch::parse_list(&text, base).map_err(|e| input_err(format!("{l}: {e}")))?);
    }
    if items.is_empty() {
        return Err(format!("no parameter files given\n\n{BATCH_USAGE}"));
    }
    args_read();
    let outputs = mb3d::batch::output_paths(&items, &opts);
    if dry {
        let mut out = std::io::stdout().lock();
        for (it, o) in items.iter().zip(&outputs) {
            let extra = if it.overrides.is_empty() { String::new() } else { format!("  ({})", it.overrides.join(", ")) };
            let state = if o.exists() && opts.skip_existing { "  [exists, skipped]" } else { "" };
            if writeln!(out, "{} -> {}{extra}{state}", it.input.display(), o.display()).is_err() {
                break; // e.g. piped into head
            }
        }
        return Ok(());
    }
    if let Some(dir) = &swarm {
        let ropts = mb3d::swarm::RunOptions { threads: opts.threads, quiet, resume: resume_policy(), ..Default::default() };
        mb3d::swarm::run_batch(std::path::Path::new(dir), &items, &outputs, &opts, &ropts, &|st| {
            if !quiet {
                mb3d::elog!("  {st}");
            }
        })?;
        if !quiet {
            mb3d::elog!("swarm done: {} pictures", outputs.len());
        }
        return Ok(());
    }
    let tty = std::io::IsTerminal::is_terminal(&std::io::stderr());
    #[cfg(feature = "gpu")]
    mb3d::gpu::set_batch(true);
    if !quiet {
        let n = mb3d::batch::new_to_card(&items, &opts);
        if n > 0 {
            mb3d::elog!(
                "  {n} formula combination{} new to the graphics card: {} shaders compile first (10-30 s each, the CPU calculates meanwhile; a compile takes up to 2 GB of memory and waits while memory is short)",
                if n == 1 { " is" } else { "s are" },
                if n == 1 { "its" } else { "their" }
            );
        }
    }
    let t0 = Instant::now();
    let (mut done, mut skipped) = (0usize, 0usize);
    let mut failed: Vec<(String, String)> = Vec::new();
    for (n, (it, out)) in items.iter().zip(&outputs).enumerate() {
        let name = it.input.display().to_string();
        let label = format!("[{}/{}] {name}", n + 1, items.len());
        let progress = |d: usize, t: usize| {
            if !quiet && tty && (d % 8 == 0 || d == t) {
                eprint!("\r  {label} {:5.1}%", 100.0 * d as f64 / t as f64);
                let _ = std::io::stderr().flush();
            }
        };
        let cr = if tty { "\r" } else { "" };
        match mb3d::batch::render_item(it, out, &opts, &progress, &|| false) {
            ItemResult::Done { output, seconds, notes } => {
                done += 1;
                if !quiet {
                    mb3d::elog!("{cr}  {label} -> {} ({:.1}s)          ", output.display(), seconds);
                    for w in notes {
                        mb3d::elog!("      note: {w}");
                    }
                }
            }
            ItemResult::Skipped { output, why } => {
                skipped += 1;
                if !quiet {
                    let w = if why == mb3d::frames::Skip::Busy { "being rendered by another process" } else { "exists" };
                    mb3d::elog!("  {label} skipped, {} {w}", output.display());
                }
            }
            ItemResult::Failed { error } => {
                if !quiet {
                    mb3d::elog!("{cr}  {label} FAILED: {error}          ");
                }
                failed.push((name, error));
            }
        }
    }
    if !quiet {
        mb3d::elog!(
            "batch done: {done} rendered, {skipped} skipped, {} failed, {}",
            failed.len(),
            fmt_dur(t0.elapsed().as_secs_f64())
        );
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} of {} files failed:\n{}",
            failed.len(),
            items.len(),
            failed.iter().map(|(n, e)| format!("  {n}: {e}")).collect::<Vec<_>>().join("\n")
        ))
    }
}

// ---------------------------------------------------------------------------
// mb3d voxel / mb3d mesh

/// "x, y, z" (or more values) as numbers.
fn parse_list_f64(s: &str, n: usize, what: &str) -> Result<Vec<f64>, String> {
    let v: Vec<f64> = s
        .split([',', ' '])
        .filter(|t| !t.trim().is_empty())
        .map(|t| t.trim().parse::<f64>().map_err(|_| format!("{what}: bad number '{t}'")))
        .collect::<Result<_, _>>()?;
    if v.len() != n {
        return Err(format!("{what}: expected {n} numbers, got {}", v.len()));
    }
    Ok(v)
}

/// Loads a scene for the exports and applies `-s` changes.
fn load_for_export(file: &str, overrides: &[String], quiet: bool) -> Result<Scene, String> {
    let (s, notes) = mb3d::animfile::load_scene(std::path::Path::new(file)).map_err(input_err)?;
    if !quiet {
        for n in notes {
            mb3d::elog!("  note: {n}");
        }
    }
    if overrides.is_empty() {
        Ok(s)
    } else {
        s.apply(&overrides.join("\n")).map_err(input_err)
    }
}

const VOXEL_USAGE: &str = "\
mb3d voxel - export the object as a stack of slice images (MB3D's voxel export)

USAGE:
    mb3d voxel FILE [OPTIONS]

FILE is a parameter file or scene, or a MB3D voxel project (.m3v) that brings
its own settings. Each slice is a 1 bit PNG (white = object), named
<name><index>.png. The stack covers 2.2 / zoom scene units around the scene
middle in the view direction (like MB3D).

OPTIONS:
    -o, --output <DIR>       Output folder (default: voxels)
        --name <NAME>        File name prefix (default: name of FILE)
        --slices <N>         Number of slices = resolution in z (default 100)
        --scale <X,Y,Z>      Box proportions (default 1,1,1; z = 1 is 2.2 / zoom)
        --offset <X,Y,Z>     Move the box (scene units)
        --axes               Slice along the scene axes instead of the view
        --iterations         Object = iterations reach the maximum (default: DE)
        --max-its <N>        Maximum iterations (default: the scene's)
        --de <F>             DE threshold in voxels (default: from the DE stop)
        --min-its <N>        In-and-outside rendering: inner limits
        --min-de <F>
        --white-outside      White background, black object
        --no-leading-zeros   name1.png instead of name000001.png
        --preview <FILE>     Only write a small preview image of the voxel object
        --save-m3v <FILE>    Save the settings as MB3D voxel project (no export
                             unless --render)
        --render             Export too when saving
    -s, --set <KEY=VALUE>    Change a scene key (may be repeated)
    -t, --threads <N>        Number of threads (default: all cores)
    -q, --quiet              No progress output
        --fresh              Calculate all slices again (a stopped export continues
                             with the slices it has not written; mb3d resume)
        --no-resume          Keep no note of the slices written
        --formulas <DIR>     Directory with .m3f formula files
        --maps <DIR>         Directory with maps
";

fn voxel_cmd(argv: &[String]) -> Result<(), String> {
    use mb3d::voxel::{ObjectTest, VoxelParams};
    let mut file: Option<String> = None;
    let mut overrides: Vec<String> = Vec::new();
    let (mut out, mut name, mut preview, mut save): (Option<String>, Option<String>, Option<String>, Option<String>) = (None, None, None, None);
    let (mut quiet, mut render_too) = (false, false);
    let mut threads = 0usize;
    let mut changes: Vec<Box<dyn Fn(&mut VoxelParams)>> = Vec::new();
    let mut slices: Option<u32> = None;
    let mut args = argv.iter();
    while let Some(a) = args.next() {
        let mut val = || args.next().cloned().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            "-h" | "--help" => {
                print!("{VOXEL_USAGE}");
                return Ok(());
            }
            "-o" | "--output" => out = Some(val()?),
            "--name" => name = Some(val()?),
            "--slices" => slices = Some(val()?.parse::<u32>().map_err(|_| "bad --slices value".to_string())?.clamp(2, 100_000)),
            "--scale" => {
                let v = parse_list_f64(&val()?, 3, "--scale")?;
                changes.push(Box::new(move |p| p.scale = [v[0].max(1e-6), v[1].max(1e-6), v[2].max(1e-6)]));
            }
            "--offset" => {
                let v = parse_list_f64(&val()?, 3, "--offset")?;
                changes.push(Box::new(move |p| p.offset = [v[0], v[1], v[2]]));
            }
            "--axes" => changes.push(Box::new(|p| p.default_orientation = true)),
            "--iterations" => changes.push(Box::new(|p| p.test = ObjectTest::Iterations)),
            "--max-its" => {
                let v: i32 = val()?.parse().map_err(|_| "bad --max-its value".to_string())?;
                changes.push(Box::new(move |p| p.max_its = v.max(1)));
            }
            "--min-its" => {
                let v: i32 = val()?.parse().map_err(|_| "bad --min-its value".to_string())?;
                changes.push(Box::new(move |p| p.min_its = v.max(0)));
            }
            "--de" => {
                let v: f64 = val()?.parse().map_err(|_| "bad --de value".to_string())?;
                changes.push(Box::new(move |p| {
                    p.de = v.max(1e-6);
                    p.min_de = p.min_de.max(p.de * 0.254);
                }));
            }
            "--min-de" => {
                let v: f64 = val()?.parse().map_err(|_| "bad --min-de value".to_string())?;
                changes.push(Box::new(move |p| p.min_de = v.max(p.de * 0.254)));
            }
            "--white-outside" => changes.push(Box::new(|p| p.white_outside = true)),
            "--no-leading-zeros" => changes.push(Box::new(|p| p.leading_zeros = false)),
            "--preview" => preview = Some(val()?),
            "--save-m3v" => save = Some(val()?),
            "--render" => render_too = true,
            "-s" | "--set" => overrides.push(val()?),
            "-t" | "--threads" => threads = val()?.parse().map_err(|_| "bad --threads value".to_string())?,
            "-q" | "--quiet" => quiet = true,
            "--formulas" => mb3d::formulas::add_formula_dir(val()?.into()),
            "--maps" => mb3d::maps::add_map_dir(val()?.into()),
            s if resume_option(s) => {}
            s if s.starts_with('-') => return Err(unknown_option(s, VOXEL_USAGE, "mb3d voxel --help")),
            s => file = Some(s.to_string()),
        }
    }
    let file = file.ok_or_else(|| format!("no parameter file given\n\n{VOXEL_USAGE}"))?;
    args_read();
    let path = std::path::Path::new(&file);
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "voxel".into());
    let (mut vp, scene) = if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("m3v")) {
        let data = std::fs::read(path).map_err(|e| input_err(format!("{file}: {e}")))?;
        let (mut vp, s, notes) = mb3d::voxel::read_m3v(&data).map_err(input_err)?;
        if !quiet {
            for n in notes {
                mb3d::elog!("  note: {n}");
            }
        }
        let s = if overrides.is_empty() { s } else { s.apply(&overrides.join("\n")).map_err(input_err)? };
        if let Some(n) = slices {
            // keep the DE threshold in proportion to the resolution
            vp.de *= n as f64 / vp.slices as f64;
            vp.min_de *= n as f64 / vp.slices as f64;
            vp.slices = n;
        }
        (vp, s)
    } else {
        let s = load_for_export(&file, &overrides, quiet)?;
        (VoxelParams::from_scene(&s, slices.unwrap_or(100)), s)
    };
    for c in &changes {
        c(&mut vp);
    }
    let (w, h) = vp.size();
    if let Some(f) = &save {
        let mut v2 = vp.clone();
        if let Some(o) = &out {
            v2.output_folder = o.clone();
        }
        std::fs::write(f, mb3d::voxel::write_m3v(&v2, &scene)).map_err(|e| output_err(&f, e))?;
        if !quiet {
            mb3d::elog!("  wrote {f}");
        }
        if !render_too && preview.is_none() {
            return Ok(());
        }
    }
    if let Some(pf) = &preview {
        let (rgb, pw, ph) = mb3d::voxel::preview(&scene, &vp, 160, threads)?;
        mb3d::png::write_rgb(pf, pw, ph, &rgb).map_err(|e| output_err(&pf, e))?;
        if !quiet {
            mb3d::elog!("  wrote preview {pf} ({pw}x{ph})");
        }
        return Ok(());
    }
    let dir = std::path::PathBuf::from(out.unwrap_or_else(|| {
        let f = vp.output_folder.clone();
        if f.is_empty() || f.contains('\\') { "voxels".into() } else { f }
    }));
    let name = name.unwrap_or(stem);
    if !quiet {
        mb3d::elog!(
            "voxel export: {} slices of {w}x{h} ({}, {}) to {}",
            vp.slices,
            if vp.test == ObjectTest::De { format!("DE < {:.3}", vp.de) } else { format!("{} iterations", vp.max_its) },
            if vp.default_orientation { "scene axes" } else { "view orientation" },
            vp.slice_file(&dir, &name, 1).display()
        );
    }
    let t0 = Instant::now();
    let tty = std::io::IsTerminal::is_terminal(&std::io::stderr());
    let progress = |i: u32, n: u32| {
        if !quiet && tty {
            eprint!("\r  slice {i}/{n}");
            let _ = std::io::stderr().flush();
        }
    };
    let (n, before) = mb3d::voxel::export_with(&scene, &vp, &dir, &name, threads, &|i, n, _| progress(i, n), &|| false, resume_policy())?;
    if !quiet {
        let note = if before > 0 { format!(" ({before} of them before: continued; --fresh starts again)") } else { String::new() };
        mb3d::elog!("\r  {n} slices written in {}{note}          ", fmt_dur(t0.elapsed().as_secs_f64()));
    }
    Ok(())
}

const MESH_USAGE: &str = "\
mb3d mesh - export the object as a triangle mesh (MB3D's BulbTracer2)

USAGE:
    mb3d mesh FILE -o OUTPUT [OPTIONS]

The distance estimate is sampled on a grid of N x N x N steps in a cube around
the scene middle (2.2 / (zoom * scale) scene units wide), and marching cubes
builds the surface where the DE is 1 / sharpness steps. OUTPUT is .obj or .ply
(as MB3D writes them, with normals and optional vertex colours) or binary .stl.
The mesh is centred and scaled to size 1.

OPTIONS:
    -o, --output <FILE>      Output mesh (.obj, .ply, .stl)
        --resolution <N>     Grid steps per side (default 128; time and size grow with N^3)
        --sharpness <F>      Surface sharpness (default 0.5; larger = closer to the
                             surface, more detail)
        --scale <F>          Size of the cube (default 0.5: twice the visible
                             2.2 / zoom; larger = smaller cube)
        --offset <X,Y,Z>     Move the cube (scene units)
        --rotate <X,Y,Z>     Turn the cube (degrees)
        --bounds <X0,X1,Y0,Y1,Z0,Z1>  Only this part of the cube (0..100 each)
        --close              Close the mesh at the bounds (for 3D printing)
        --islands <PCT>      Drop the loose pieces smaller than PCT percent of the
                             largest piece's triangles (the flying parts)
        --decimate <PCT>     Reduce the mesh to PCT percent of its vertices
                             (vertex clustering)
        --colors             Vertex colours from the palette
        --smooth <N>         Taubin smoothing passes afterwards
    -s, --set <KEY=VALUE>    Change a scene key (may be repeated)
    -t, --threads <N>        Number of threads (default: all cores)
    -q, --quiet              No progress output
        --fresh              Start again (a stopped export continues where it was;
                             mb3d resume)
        --no-resume          Keep no checkpoint of this export
        --formulas <DIR>     Directory with .m3f formula files
        --maps <DIR>         Directory with maps
";

fn mesh_cmd(argv: &[String]) -> Result<(), String> {
    let mut mp = mb3d::mesh::MeshParams::default();
    let mut file: Option<String> = None;
    let mut out: Option<String> = None;
    let mut overrides: Vec<String> = Vec::new();
    let mut quiet = false;
    let mut threads = 0usize;
    let mut args = argv.iter();
    while let Some(a) = args.next() {
        let mut val = || args.next().cloned().ok_or_else(|| format!("{a} needs a value"));
        let num = |v: String, what: &str| v.trim().parse::<f64>().map_err(|_| format!("bad {what} value"));
        match a.as_str() {
            "-h" | "--help" => {
                print!("{MESH_USAGE}");
                return Ok(());
            }
            "-o" | "--output" => out = Some(val()?),
            "--resolution" => mp.resolution = num(val()?, "--resolution")?.clamp(4.0, 4096.0) as usize,
            "--sharpness" => mp.sharpness = num(val()?, "--sharpness")?,
            "--scale" => mp.scale = num(val()?, "--scale")?.max(1e-9),
            "--offset" => {
                let v = parse_list_f64(&val()?, 3, "--offset")?;
                mp.offset = [v[0], v[1], v[2]];
            }
            "--rotate" => {
                let v = parse_list_f64(&val()?, 3, "--rotate")?;
                mp.angles = [v[0], v[1], v[2]];
            }
            "--bounds" => {
                let v = parse_list_f64(&val()?, 6, "--bounds")?;
                mp.bounds = [[v[0], v[1]], [v[2], v[3]], [v[4], v[5]]];
            }
            "--close" => mp.close = true,
            "--colors" | "--colours" => mp.colors = true,
            "--smooth" => mp.smooth = num(val()?, "--smooth")?.clamp(0.0, 1000.0) as u32,
            "--islands" => mp.islands = num(val()?, "--islands")?.clamp(0.0, 100.0),
            "--decimate" => mp.decimate = num(val()?, "--decimate")?.clamp(0.1, 100.0),
            "-s" | "--set" => overrides.push(val()?),
            "-t" | "--threads" => threads = val()?.parse().map_err(|_| "bad --threads value".to_string())?,
            "-q" | "--quiet" => quiet = true,
            "--formulas" => mb3d::formulas::add_formula_dir(val()?.into()),
            "--maps" => mb3d::maps::add_map_dir(val()?.into()),
            s if resume_option(s) => {}
            s if s.starts_with('-') => return Err(unknown_option(s, MESH_USAGE, "mb3d mesh --help")),
            s => file = Some(s.to_string()),
        }
    }
    let file = file.ok_or_else(|| format!("no parameter file given\n\n{MESH_USAGE}"))?;
    args_read();
    let out = out.ok_or("no output file given (-o mesh.obj / .ply / .stl)")?;
    let ext = std::path::Path::new(&out).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if !["obj", "ply", "stl"].contains(&ext.as_str()) {
        return Err(format!("{out}: use .obj, .ply or .stl"));
    }
    let scene = load_for_export(&file, &overrides, quiet)?;
    if !quiet {
        mb3d::elog!("mesh export: {0}x{0}x{0} grid, sharpness {1}, scale {2}", mp.resolution, mp.sharpness, mp.scale);
        if let Some(d) = mb3d::mesh::de_stop_for(&scene, &mp) {
            mb3d::elog!("  note: DE stop {} lowered to {d:.4} for this sharpness (inside points must stay inside)", scene.de_stop);
        }
    }
    let t0 = Instant::now();
    let tty = std::io::IsTerminal::is_terminal(&std::io::stderr());
    let progress = |i: usize, n: usize| {
        if !quiet && tty && (i % 4 == 0 || i == n) {
            eprint!("\r  {:5.1}%", 100.0 * i as f64 / n as f64);
            let _ = std::io::stderr().flush();
        }
    };
    let ck = mb3d::mesh::MeshCheckpoint::open(&scene, &mp, &ck_name(&out), resume_policy());
    resumed_note(ck.as_ref().map(|c| c.store()), "planes", quiet);
    let mesh = mb3d::mesh::trace_with(&scene, &mp, threads, &progress, &|| false, ck.as_ref())?;
    if mesh.faces.is_empty() {
        return Err("no surface found in the cube (check --scale, --offset and --sharpness)".into());
    }
    mesh.save(std::path::Path::new(&out))?;
    if let Some(c) = ck {
        c.finish();
    }
    if !quiet {
        let (e, open, _) = mesh.edge_stats();
        mb3d::elog!(
            "\r  {} vertices, {} triangles{} in {}, wrote {out}",
            mesh.vertices.len(),
            mesh.faces.len(),
            if open == 0 { ", closed".to_string() } else { format!(", {open} of {e} edges open") },
            fmt_dur(t0.elapsed().as_secs_f64())
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// mb3d inverse-points

const INVERSE_POINTS_USAGE: &str = "\
mb3d inverse-points - experimental, verified Chaos Game points

USAGE:
    mb3d inverse-points FILE [-o image.png] [OPTIONS]

This uses a table of known inverse branches and checks the generated points
with MB3D's forward distance estimator. It currently supports the standard
NewMengerIFS formula only. Unsupported formulas and hybrids are rejected;
use orbit-trails or glow-shell for those scenes.

OPTIONS:
    -o, --output <FILE>      Output PNG (default: inverse-points.png)
    -W, --width <N>          Width (default 960)
    -H, --height <N>         Height (default 540)
        --samples <N>        Chaos Game points (default 1000000)
        --seed <N>           Repeatable random seed (default 1)
        --exposure <F>       Lift faint density (default 3; 0.01..100)
        --glow <F>           Emitted-light bloom strength (default 1; 0 disables)
        --filter <F>         Sample softness in pixels (default 0.8; 0.5..4)
        --color-shift <DEG>  Rotate the palette
        --depth-color <F>    Palette change through depth (default 0.08)
        --saturation <F>     Palette saturation (default 1; 0 = grey)
    -t, --threads <N>        CPU workers (default: all cores)
    -s, --set <KEY=VALUE>    Change a scene key (may be repeated)
    -q, --quiet              No progress output
        --formulas <DIR>     Directory with .m3f formula files
        --maps <DIR>         Directory with maps
";

fn inverse_points_cmd(argv: &[String]) -> Result<(), String> {
    let mut opt = mb3d::inverse_points::InversePointsParams::default();
    let mut file: Option<String> = None;
    let mut output = "inverse-points.png".to_string();
    let mut overrides: Vec<String> = Vec::new();
    let mut quiet = false;
    let mut args = argv.iter();
    while let Some(a) = args.next() {
        let mut val = || args.next().cloned().ok_or_else(|| format!("{a} needs a value"));
        let integer = |s: String, what: &str| {
            s.parse::<usize>().map_err(|_| format!("bad {what} value"))
        };
        let number = |s: String, what: &str| {
            s.parse::<f32>().map_err(|_| format!("bad {what} value"))
        };
        match a.as_str() {
            "-h" | "--help" => {
                print!("{INVERSE_POINTS_USAGE}");
                return Ok(());
            }
            "-o" | "--output" => output = val()?,
            "-W" | "--width" => opt.width = integer(val()?, "width")?.clamp(2, 16_384),
            "-H" | "--height" => opt.height = integer(val()?, "height")?.clamp(2, 16_384),
            "--samples" => {
                opt.samples = integer(val()?, "sample count")?.clamp(1, 1_000_000_000)
            }
            "--seed" => opt.seed = val()?.parse().map_err(|_| "bad --seed value".to_string())?,
            "--exposure" => opt.exposure = number(val()?, "exposure")?.clamp(0.01, 100.0),
            "--glow" => opt.glow = number(val()?, "glow")?.clamp(0.0, 5.0),
            "--filter" => opt.filter = number(val()?, "filter")?.clamp(0.5, 4.0),
            "--color-shift" => opt.color_shift = number(val()?, "color shift")? / 360.0,
            "--depth-color" => {
                opt.depth_color = number(val()?, "depth color")?.clamp(-2.0, 2.0)
            }
            "--saturation" => opt.saturation = number(val()?, "saturation")?.clamp(0.0, 3.0),
            "-t" | "--threads" => {
                opt.threads = integer(val()?, "thread count")?.clamp(1, 128)
            }
            "-s" | "--set" => overrides.push(val()?),
            "-q" | "--quiet" => quiet = true,
            "--formulas" => mb3d::formulas::add_formula_dir(val()?.into()),
            "--maps" => mb3d::maps::add_map_dir(val()?.into()),
            s if s.starts_with('-') => {
                return Err(unknown_option(
                    s,
                    INVERSE_POINTS_USAGE,
                    "mb3d inverse-points --help",
                ))
            }
            s if file.is_none() => file = Some(s.to_string()),
            s => return Err(format!("more than one parameter file given ('{s}')")),
        }
    }
    let file = file.ok_or_else(|| format!("no parameter file given\n\n{INVERSE_POINTS_USAGE}"))?;
    args_read();
    if !output.to_ascii_lowercase().ends_with(".png") {
        return Err(format!("{output}: use .png"));
    }
    let scene = load_for_export(&file, &overrides, quiet)?;
    if !quiet {
        mb3d::elog!(
            "inverse points: {}x{}, {} samples, seed {}",
            opt.width,
            opt.height,
            opt.samples,
            opt.seed
        );
    }
    let tty = std::io::IsTerminal::is_terminal(&std::io::stderr());
    let progress = |i: usize, n: usize| {
        if !quiet && tty {
            eprint!("\r  {:5.1}%", 100.0 * i as f64 / n.max(1) as f64);
            let _ = std::io::stderr().flush();
        }
    };
    let t0 = Instant::now();
    let image = mb3d::inverse_points::render(&scene, &opt, &progress)?;
    mb3d::png::write_rgb(&output, image.width, image.height, &image.rgb)
        .map_err(|e| output_err(&output, e))?;
    if !quiet {
        mb3d::elog!(
            "\r  {} accepted, {} rejected ({}) in {}, wrote {output}",
            image.accepted,
            image.rejected,
            image.formula,
            fmt_dur(t0.elapsed().as_secs_f64())
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// mb3d glow-shell

const GLOW_SHELL_USAGE: &str = "\
mb3d glow-shell - experimental luminous density around a dIFS shape

USAGE:
    mb3d glow-shell FILE [-o image.png] [OPTIONS]

Random points in the scene's visible volume are evaluated with the real dIFS
distance function. Points close to the surface form a soft, translucent shell,
integrated through the scene view and coloured with its palette.
This is surface-density rendering, not a JWildFire chaos game.

OPTIONS:
    -o, --output <FILE>      Output PNG (default: glow-shell.png)
    -W, --width <N>          Width (default 960)
    -H, --height <N>         Height (default 540)
        --quality <LEVEL>    draft, normal or high (sets samples and filter)
        --samples <N>        Volume samples (default 2000000)
        --seed <N>           Repeatable random seed (default 1)
        --thickness <F>      Shell width as part of view height; 0 = auto (default 0)
        --depth <F>          Sampled depth relative to view height (default 1)
        --exposure <F>       Lift faint density (default 5; 0.01..100)
        --glow <F>           Emitted-light bloom strength (default 1; 0 disables)
        --filter <F>         Sample softness in pixels (default 1.15; 0.5..4)
        --occlusion <MODE>   transparent, soft (default), or opaque
        --color-shift <DEG>  Rotate the palette
        --depth-color <F>    Palette change through the volume (default 0.16)
        --saturation <F>     Palette saturation (default 1; 0 = grey)
        --uniform            Disable adaptive near-surface sampling
    -t, --threads <N>        CPU workers (default: all cores)
    -s, --set <KEY=VALUE>    Change a scene key (may be repeated)
    -q, --quiet              No progress output
        --formulas <DIR>     Directory with .m3f formula files
        --maps <DIR>         Directory with maps
";

fn glow_shell_cmd(argv: &[String]) -> Result<(), String> {
    let mut opt = mb3d::glow_shell::GlowShellParams::default();
    let mut file: Option<String> = None;
    let mut output = "glow-shell.png".to_string();
    let mut overrides: Vec<String> = Vec::new();
    let mut quiet = false;
    let mut args = argv.iter();
    while let Some(a) = args.next() {
        let mut val = || args.next().cloned().ok_or_else(|| format!("{a} needs a value"));
        let integer = |s: String, what: &str| s.parse::<usize>().map_err(|_| format!("bad {what} value"));
        let number = |s: String, what: &str| s.parse::<f64>().map_err(|_| format!("bad {what} value"));
        match a.as_str() {
            "-h" | "--help" => { print!("{GLOW_SHELL_USAGE}"); return Ok(()); }
            "-o" | "--output" => output = val()?,
            "-W" | "--width" => opt.width = integer(val()?, "width")?.clamp(2, 16_384),
            "-H" | "--height" => opt.height = integer(val()?, "height")?.clamp(2, 16_384),
            "--quality" => match val()?.as_str() {
                "draft" => { opt.samples = 250_000; opt.filter = 1.5; }
                "normal" => { opt.samples = 2_000_000; opt.filter = 1.15; }
                "high" => { opt.samples = 8_000_000; opt.filter = 0.9; }
                q => return Err(format!("--quality: {q}? (draft, normal or high)")),
            },
            "--samples" => opt.samples = integer(val()?, "sample count")?.clamp(1, 1_000_000_000),
            "--seed" => opt.seed = val()?.parse().map_err(|_| "bad --seed value".to_string())?,
            "--thickness" => {
                let v = val()?;
                // Keep accepting the older "auto" spelling in scripts, but
                // present this as a numeric option: zero selects estimation.
                opt.thickness = if v.eq_ignore_ascii_case("auto") {
                    0.0
                } else {
                    let thickness = number(v, "thickness")?;
                    if thickness <= 0.0 { 0.0 } else { thickness.clamp(0.00001, 1.0) }
                };
            }
            "--depth" => opt.depth = number(val()?, "depth")?.clamp(0.01, 8.0),
            "--exposure" => opt.exposure = number(val()?, "exposure")?.clamp(0.01, 100.0) as f32,
            "--glow" => opt.glow = number(val()?, "glow")?.clamp(0.0, 5.0) as f32,
            "--filter" => opt.filter = number(val()?, "filter")?.clamp(0.5, 4.0) as f32,
            "--occlusion" => {
                let v = val()?;
                opt.occlusion = mb3d::glow_shell::DepthOcclusion::parse(&v)
                    .ok_or_else(|| format!("--occlusion: {v}? (transparent, soft or opaque)"))?;
            }
            "--color-shift" => opt.color_shift = (number(val()?, "color shift")? / 360.0) as f32,
            "--depth-color" => opt.depth_color = number(val()?, "depth color")?.clamp(-2.0, 2.0) as f32,
            "--saturation" => opt.saturation = number(val()?, "saturation")?.clamp(0.0, 3.0) as f32,
            "--uniform" => opt.adaptive = false,
            "-t" | "--threads" => opt.threads = integer(val()?, "thread count")?.clamp(1, 128),
            "-s" | "--set" => overrides.push(val()?),
            "-q" | "--quiet" => quiet = true,
            "--formulas" => mb3d::formulas::add_formula_dir(val()?.into()),
            "--maps" => mb3d::maps::add_map_dir(val()?.into()),
            s if s.starts_with('-') => return Err(unknown_option(s, GLOW_SHELL_USAGE, "mb3d glow-shell --help")),
            s if file.is_none() => file = Some(s.to_string()),
            s => return Err(format!("more than one parameter file given ('{s}')")),
        }
    }
    let file = file.ok_or_else(|| format!("no parameter file given\n\n{GLOW_SHELL_USAGE}"))?;
    args_read();
    if !output.to_ascii_lowercase().ends_with(".png") {
        return Err(format!("{output}: use .png"));
    }
    let scene = load_for_export(&file, &overrides, quiet)?;
    if !quiet {
        mb3d::elog!("dIFS glow shell: {}x{}, {} samples, seed {}", opt.width, opt.height, opt.samples, opt.seed);
    }
    let tty = std::io::IsTerminal::is_terminal(&std::io::stderr());
    let progress = |i: usize, n: usize| {
        if !quiet && tty {
            eprint!("\r  {:5.1}%", 100.0 * i as f64 / n as f64);
            let _ = std::io::stderr().flush();
        }
    };
    let t0 = Instant::now();
    let image = mb3d::glow_shell::render(&scene, &opt, &progress)?;
    mb3d::png::write_rgb(&output, image.width, image.height, &image.rgb).map_err(|e| output_err(&output, e))?;
    if !quiet {
        mb3d::elog!(
            "\r  {} near-surface samples, thickness {:.6}, in {}, wrote {output}",
            image.accepted,
            image.thickness,
            fmt_dur(t0.elapsed().as_secs_f64())
        );
    }
    Ok(())
}

const ORBIT_TRAILS_USAGE: &str = "\
mb3d orbit-trails - experimental MB3D formula paths as luminous density

USAGE:
    mb3d orbit-trails FILE [-o image.png] [OPTIONS]

This draws the points each orbit visits (a 3D Buddhabrot). It is not a
fractal flame renderer and does not read JWildFire .flame files.
It samples the volume shown by the scene, runs the scene's formulas and hybrid
order, projects every visited vector through the scene's view, and tone maps
the accumulated density with the scene palette.

OPTIONS:
    -o, --output <FILE>      Output PNG (default: orbit-trails.png)
    -W, --width <N>          Width (default 960)
    -H, --height <N>         Height (default 540)
        --quality <LEVEL>    draft, normal or high (sets samples and filter)
        --samples <N>        Starting points (default 750000; more is smoother)
        --steps <N>          Orbit iterations (default: scene iterations)
        --burn <N>           Do not draw the first N vectors (default 4)
        --seed <N>           Repeatable random seed (default 1)
        --depth <F>          Seed-volume depth (default 0 = view plane; 1 = full box)
        --exposure <F>       Lift faint paths (default 3; 0.01..100)
        --glow <F>           Emitted-light bloom strength (default 1; 0 disables)
        --core <F>           Bounded-orbit brightness (default 0.02; 0..1)
        --filter <F>         Sample softness in pixels (default 0.8; 0.5..4)
        --color-shift <DEG>  Rotate the palette
        --depth-color <F>    Palette change with orbit depth (default 0.08)
        --saturation <F>     Palette saturation (default 1; 0 = grey)
    -t, --threads <N>        CPU workers (default: all cores)
    -s, --set <KEY=VALUE>    Change a scene key (may be repeated)
    -q, --quiet              No progress output
        --formulas <DIR>     Directory with .m3f formula files
        --maps <DIR>         Directory with maps
";

fn orbit_trails_cmd(argv: &[String]) -> Result<(), String> {
    let mut opt = mb3d::orbit_trails::OrbitTrailsParams::default();
    let mut file: Option<String> = None;
    let mut output = "orbit-trails.png".to_string();
    let mut overrides: Vec<String> = Vec::new();
    let mut quiet = false;
    let mut args = argv.iter();
    while let Some(a) = args.next() {
        let mut val = || args.next().cloned().ok_or_else(|| format!("{a} needs a value"));
        let integer = |s: String, what: &str| s.parse::<usize>().map_err(|_| format!("bad {what} value"));
        let number = |s: String, what: &str| s.parse::<f32>().map_err(|_| format!("bad {what} value"));
        match a.as_str() {
            "-h" | "--help" => {
                print!("{ORBIT_TRAILS_USAGE}");
                return Ok(());
            }
            "-o" | "--output" => output = val()?,
            "-W" | "--width" => opt.width = integer(val()?, "width")?.clamp(2, 16_384),
            "-H" | "--height" => opt.height = integer(val()?, "height")?.clamp(2, 16_384),
            "--quality" => match val()?.as_str() {
                "draft" => { opt.samples = 150_000; opt.filter = 1.3; }
                "normal" => { opt.samples = 750_000; opt.filter = 0.8; }
                "high" => { opt.samples = 3_000_000; opt.filter = 0.65; }
                q => return Err(format!("--quality: {q}? (draft, normal or high)")),
            },
            "--samples" => opt.samples = integer(val()?, "sample count")?.clamp(1, 1_000_000_000),
            "--steps" => opt.iterations = Some(integer(val()?, "step count")?.clamp(1, 10_000) as i32),
            "--burn" => opt.burn = integer(val()?, "burn count")?.clamp(0, 10_000) as i32,
            "--seed" => opt.seed = val()?.parse().map_err(|_| "bad --seed value".to_string())?,
            "--depth" => opt.depth = number(val()?, "depth")?.clamp(0.0, 4.0) as f64,
            "--exposure" => opt.exposure = number(val()?, "exposure")?.clamp(0.01, 100.0),
            "--glow" => opt.glow = number(val()?, "glow")?.clamp(0.0, 5.0),
            "--core" => opt.core = number(val()?, "core")?.clamp(0.0, 1.0),
            "--filter" => opt.filter = number(val()?, "filter")?.clamp(0.5, 4.0),
            "--color-shift" => opt.color_shift = number(val()?, "color shift")? / 360.0,
            "--depth-color" => opt.depth_color = number(val()?, "depth color")?.clamp(-2.0, 2.0),
            "--saturation" => opt.saturation = number(val()?, "saturation")?.clamp(0.0, 3.0),
            "-t" | "--threads" => opt.threads = integer(val()?, "thread count")?.clamp(1, 128),
            "-s" | "--set" => overrides.push(val()?),
            "-q" | "--quiet" => quiet = true,
            "--formulas" => mb3d::formulas::add_formula_dir(val()?.into()),
            "--maps" => mb3d::maps::add_map_dir(val()?.into()),
            s if s.starts_with('-') => return Err(unknown_option(s, ORBIT_TRAILS_USAGE, "mb3d orbit-trails --help")),
            s if file.is_none() => file = Some(s.to_string()),
            s => return Err(format!("more than one parameter file given ('{s}')")),
        }
    }
    let file = file.ok_or_else(|| format!("no parameter file given\n\n{ORBIT_TRAILS_USAGE}"))?;
    args_read();
    if !output.to_ascii_lowercase().ends_with(".png") {
        return Err(format!("{output}: use .png"));
    }
    let scene = load_for_export(&file, &overrides, quiet)?;
    if !quiet {
        mb3d::elog!("orbit trails: {}x{}, {} samples, seed {}", opt.width, opt.height, opt.samples, opt.seed);
    }
    let tty = std::io::IsTerminal::is_terminal(&std::io::stderr());
    let progress = |i: usize, n: usize| {
        if !quiet && tty {
            eprint!("\r  {:5.1}%", 100.0 * i as f64 / n as f64);
            let _ = std::io::stderr().flush();
        }
    };
    let t0 = Instant::now();
    let image = mb3d::orbit_trails::render(&scene, &opt, &progress)?;
    mb3d::png::write_rgb(&output, image.width, image.height, &image.rgb).map_err(|e| output_err(&output, e))?;
    if !quiet {
        mb3d::elog!(
            "\r  {} paths plotted ({} escaped, {} bounded) in {}, wrote {output}",
            image.plotted,
            image.escaped,
            image.bounded,
            fmt_dur(t0.elapsed().as_secs_f64())
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// mb3d splat

const SPLAT_USAGE: &str = "\
mb3d splat - export the object as 3D Gaussian splats (not in MB3D)

USAGE:
    mb3d splat FILE -o OUTPUT.ply [OPTIONS]

The object is calculated from several directions around the scene middle (the
scene's own view first), or from the camera in every direction when the scene
is seen from inside (--around), and every pixel of the object becomes a flat Gaussian
on the surface with the colour it has in the picture: lights, shadows,
occlusion and reflections included, the lights fixed to the object as they
light the scene's view. OUTPUT is the PLY file of 3D Gaussian splatting, which
Blender (5.3 on), SuperSplat and other splat viewers open. It is in the
scene's view: x right, y into the picture, z up, the middle at 0 and the
object scaled to a radius of 1. The depth of field, clouds, glow, vignette and
the ground plane are left out. A splat takes about 160 bytes (--sh 0: 68).

OPTIONS:
    -o, --output <FILE>      Output file (.ply)
        --around <WHERE>     middle: the camera goes around the scene middle (an object
                             seen from outside); camera: the camera stays and looks
                             in every direction (a scene seen from inside, 110 degree
                             views, the eye at 0 in the file); auto (default): camera
                             when the object fills the scene's whole picture
        --views <N>          Directions to calculate from (default 16)
        --size <N>           Width and height of each view in pixels (default 640;
                             the number of splats grows with N^2; around the camera
                             the views are wide, a larger size keeps more detail)
        --sigma <F>          Splat width as a part of a pixel (default 0.5)
        --sh <0..3>          Colours that change with the viewing direction, so that
                             highlights move as in the pictures: the degree of the
                             spherical harmonics (default 2; 0 = one colour per
                             splat, the smallest file)
    -s, --set <KEY=VALUE>    Change a scene key (may be repeated)
    -t, --threads <N>        Number of threads (default: all cores)
    -q, --quiet              No progress output
        --formulas <DIR>     Directory with .m3f formula files
        --maps <DIR>         Directory with maps
";

fn splat_cmd(argv: &[String]) -> Result<(), String> {
    let mut sp = mb3d::splat::SplatParams::default();
    let mut file: Option<String> = None;
    let mut out: Option<String> = None;
    let mut overrides: Vec<String> = Vec::new();
    let mut quiet = false;
    let mut args = argv.iter();
    while let Some(a) = args.next() {
        let mut val = || args.next().cloned().ok_or_else(|| format!("{a} needs a value"));
        let num = |v: String, what: &str| v.trim().parse::<f64>().map_err(|_| format!("bad {what} value"));
        match a.as_str() {
            "-h" | "--help" => {
                print!("{SPLAT_USAGE}");
                return Ok(());
            }
            "-o" | "--output" => out = Some(val()?),
            "--views" => sp.views = num(val()?, "--views")?.clamp(1.0, 1000.0) as usize,
            "--size" => sp.size = num(val()?, "--size")?.clamp(16.0, 8192.0) as i32,
            "--sigma" => sp.sigma = num(val()?, "--sigma")?.clamp(0.05, 5.0),
            "--sh" => sp.degree = num(val()?, "--sh")?.clamp(0.0, 3.0) as u8,
            "--around" => {
                let v = val()?;
                sp.around = mb3d::splat::Around::parse(&v).ok_or_else(|| format!("--around: {v}? (middle, camera or auto)"))?;
            }
            "-s" | "--set" => overrides.push(val()?),
            "-t" | "--threads" => overrides.push(format!("threads = {}", val()?)),
            "-q" | "--quiet" => quiet = true,
            "--formulas" => mb3d::formulas::add_formula_dir(val()?.into()),
            "--maps" => mb3d::maps::add_map_dir(val()?.into()),
            s if s.starts_with('-') => return Err(unknown_option(s, SPLAT_USAGE, "mb3d splat --help")),
            s => file = Some(s.to_string()),
        }
    }
    let file = file.ok_or_else(|| format!("no parameter file given\n\n{SPLAT_USAGE}"))?;
    args_read();
    let out = out.ok_or("no output file given (-o splats.ply)")?;
    if !out.to_ascii_lowercase().ends_with(".ply") {
        return Err(format!("{out}: use .ply"));
    }
    let scene = load_for_export(&file, &overrides, quiet)?;
    if !quiet {
        mb3d::elog!("splat export: {} views of {}x{} pixels", sp.views, sp.size, sp.size);
    }
    let t0 = Instant::now();
    let tty = std::io::IsTerminal::is_terminal(&std::io::stderr());
    let progress = |i: usize, n: usize| {
        if !quiet && tty {
            eprint!("\r  view {}/{n}", (i + 1).min(n));
            let _ = std::io::stderr().flush();
        }
    };
    let r = mb3d::splat::export(&scene, &sp, &progress, &|| false)?;
    if r.splats.is_empty() {
        return Err("the object is in none of the views".into());
    }
    mb3d::splat::write_ply(std::path::Path::new(&out), &r, sp.degree)?;
    if !quiet {
        mb3d::elog!(
            "\r  {} splats ({} before the overlaps were removed), views around the {}, in {}, wrote {out}",
            r.splats.len(),
            r.raw,
            r.around.name(),
            fmt_dur(t0.elapsed().as_secs_f64())
        );
        if r.cut_views > 0 {
            mb3d::elog!("  note: the object reaches the edge of {} of the {} views and may be cut off there (zoom out a little)", r.cut_views, sp.views);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// mb3d mutagen

const MUTAGEN_USAGE: &str = "\
mb3d mutagen - random variations of a parameter set (MB3D's MutaGen)

USAGE:
    mb3d mutagen FILE [-o DIR] [OPTIONS]

Makes one generation: FILE is the parent (1), it gets two children (1.1, 1.2),
four grandchildren and eight great-grandchildren, each a mutation of its
parent (formulas added, replaced or removed, formula options, julia mode,
iteration counts). Each child is the best of up to 9 candidates that were
tried as tiny images. DIR gets <label>.m3p and <label>.png for every member,
sheet.png with the whole family and members.txt. Pick a member and run
mb3d mutagen on its .m3p for the next generation.

OPTIONS:
    -o, --output <DIR>       Output folder (default: mutagen)
        --size <W>           Preview width (default 160)
        --seed <N>           Random seed (default: from the clock)
        --formula-weight <F> Chance to change the formulas (default 0.75)
        --params-weight <F>  Chance to change formula options (default 1.0)
        --params-strength <F> How much (default 1.0)
        --julia-weight <F>   Chance to change julia mode (default 0.5)
        --julia-strength <F>
        --its-weight <F>     Chance to change iteration counts (default 0.5)
        --its-strength <F>
        --no-probing         Take the first mutation, no probe images
    -s, --set <KEY=VALUE>    Change a scene key of FILE first (may be repeated)
    -t, --threads <N>        Number of threads
    -q, --quiet              No progress output
        --formulas <DIR>     Directory with .m3f formula files (the formulas
                             that mutations can add come from here)
        --maps <DIR>         Directory with maps
";

fn mutagen_cmd(argv: &[String]) -> Result<(), String> {
    use mb3d::mutagen::{MutationConfig, Rng};
    let mut cfg = MutationConfig::default();
    let (mut file, mut out): (Option<String>, String) = (None, "mutagen".into());
    let mut overrides: Vec<String> = Vec::new();
    let (mut size, mut threads, mut quiet) = (160usize, 0usize, false);
    let mut seed: Option<u64> = None;
    let mut args = argv.iter();
    while let Some(a) = args.next() {
        let mut val = || args.next().cloned().ok_or_else(|| format!("{a} needs a value"));
        let f = |v: String| v.trim().parse::<f64>().map_err(|_| format!("bad value for {a}"));
        match a.as_str() {
            "-h" | "--help" => {
                print!("{MUTAGEN_USAGE}");
                return Ok(());
            }
            "-o" | "--output" => out = val()?,
            "--size" => size = f(val()?)?.clamp(16.0, 1024.0) as usize,
            "--seed" => seed = Some(val()?.trim().parse().map_err(|_| "bad --seed value".to_string())?),
            "--formula-weight" => cfg.formula_weight = f(val()?)?,
            "--params-weight" => cfg.params_weight = f(val()?)?,
            "--params-strength" => cfg.params_strength = f(val()?)?,
            "--julia-weight" => cfg.julia_weight = f(val()?)?,
            "--julia-strength" => cfg.julia_strength = f(val()?)?,
            "--its-weight" => cfg.iterations_weight = f(val()?)?,
            "--its-strength" => cfg.iterations_strength = f(val()?)?,
            "--no-probing" => cfg.probing = false,
            "-s" | "--set" => overrides.push(val()?),
            "-t" | "--threads" => threads = val()?.parse().map_err(|_| "bad --threads value".to_string())?,
            "-q" | "--quiet" => quiet = true,
            "--formulas" => mb3d::formulas::add_formula_dir(val()?.into()),
            "--maps" => mb3d::maps::add_map_dir(val()?.into()),
            s if s.starts_with('-') => return Err(unknown_option(s, MUTAGEN_USAGE, "mb3d mutagen --help")),
            s => file = Some(s.to_string()),
        }
    }
    let file = file.ok_or_else(|| format!("no parameter file given\n\n{MUTAGEN_USAGE}"))?;
    args_read();
    let scene = load_for_export(&file, &overrides, quiet)?;
    let dir = std::path::PathBuf::from(&out);
    std::fs::create_dir_all(&dir).map_err(|e| output_err(&out, e))?;
    let seed = seed.unwrap_or_else(|| {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1)
    });
    let mut rng = Rng::new(seed);
    if !quiet {
        mb3d::elog!("mutagen: {} formulas to choose from, seed {seed}", mb3d::mutagen::formula_names().len());
    }
    let t0 = Instant::now();
    let ph = (size as f64 * scene.height as f64 / scene.width.max(1) as f64).round().max(2.0) as usize;
    let mut previews: Vec<Vec<u8>> = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    let mut err: Option<String> = None;
    let mut on_member = |i: usize, m: &mb3d::mutagen::Member| {
        let label = mb3d::mutagen::TREE[i - 1].0;
        let p = dir.join(format!("{label}.m3p"));
        if let Err(e) = std::fs::write(&p, mb3d::m3p::write(&m.scene)) {
            err = Some(format!("{}: {e}", p.display()));
        }
        let img = mb3d::mutagen::preview(&m.scene, size, ph, false, threads)
            .map(|(rgb, w, h)| if (w, h) == (size, ph) { rgb } else { vec![0; size * ph * 3] })
            .unwrap_or_else(|_| vec![0; size * ph * 3]);
        let _ = mb3d::png::write_rgb(&dir.join(format!("{label}.png")).to_string_lossy(), size, ph, &img);
        previews.push(img);
        let cap = mb3d::mutagen::caption(&m.scene);
        lines.push(format!("{label:8} {cap}"));
        if !quiet {
            mb3d::elog!("  {i:2}/15  {label:8} {cap}");
        }
    };
    mb3d::mutagen::generation(&cfg, &scene, &mut rng, threads, &mut on_member, &|| false)?;
    if let Some(e) = err {
        return Err(e);
    }
    let (sheet, sw, sh) = mb3d::mutagen::contact_sheet(&previews, size, ph);
    mb3d::png::write_rgb(&dir.join("sheet.png").to_string_lossy(), sw, sh, &sheet).map_err(|e| format!("sheet.png: {e}"))?;
    std::fs::write(dir.join("members.txt"), format!("# mutagen of {file}, seed {seed}\n{}\n", lines.join("\n")))
        .map_err(|e| format!("members.txt: {e}"))?;
    if !quiet {
        mb3d::elog!("done in {}: {}/sheet.png, <label>.m3p for each member", fmt_dur(t0.elapsed().as_secs_f64()), out);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// mb3d montecarlo

const MC_USAGE: &str = "\
mb3d montecarlo - path traced rendering (MB3D's Monte Carlo renderer)

USAGE:
    mb3d montecarlo FILE [-o image.png] [OPTIONS]

FILE is a parameter file or scene, or a Monte Carlo file (.m3c) to continue.
The image is refined in passes: the first pass shoots 4 rays per pixel, each
further pass adds rays where the image is still noisy. Rendering stops when
the average ray count, the pass count or the time limit is reached; the
image is written after every pass. The MC settings are scene keys
(mc_depth, mc_reflections, mc_transparency, ... see README) and can be
changed with --set.

OPTIONS:
    -o, --output <FILE>      Output PNG (default: <name>.png)
        --rays <N>           Stop at N rays per pixel on average (default 64)
        --passes <N>         Stop after N passes
        --time <SECONDS>     Stop after this time
        --m3c <FILE>         Save the state as MB3D Monte Carlo file after every
                             pass (continue later, also in MB3D)
        --exposure <N>       0..255 (default: the file's, 128 = 1)
        --saturation <N>     0..127 (32 = 1)
        --denoise [SIGMA]    DCT noise filter on the written picture (GIMP's Denoise DCT):
                             the noise strength SIGMA (0..255), default: 64 / rays per
                             pixel (at most 12); the --m3c records stay unfiltered
        --denoise-ai         Neural noise filter on the written picture instead: Intel
                             Open Image Denoise (installed with the program, or the
                             system's; MB3D_OIDN names its folder); --m3c unfiltered
        --scale <F>          Scale the image size
    -s, --set <KEY=VALUE>    Change a scene key (may be repeated)
    -t, --threads <N>        Number of threads (default: all cores)
    -q, --quiet              No progress output
        --swarm <DIR>        Render with the swarm: the instances that watch this shared
                             folder each calculate blocks of passes, averaged at the end
        --units <N>          Blocks of the swarm render (default: two per instance)
        --fresh              Start again, also when an unfinished render of the same
                             picture was kept (by default it continues; mb3d resume)
        --no-resume          Keep no checkpoint of this render
        --formulas <DIR>     Directory with .m3f formula files
        --maps <DIR>         Directory with maps
";

fn mc_cmd(argv: &[String]) -> Result<(), String> {
    let (mut file, mut out, mut m3c): (Option<String>, Option<String>, Option<String>) = (None, None, None);
    let mut overrides: Vec<String> = Vec::new();
    let (mut threads, mut quiet) = (0usize, false);
    let (mut rays, mut passes, mut time) = (None::<f64>, None::<u32>, None::<f64>);
    let (mut exposure, mut saturation, mut scale) = (None::<u8>, None::<u8>, None::<f64>);
    // the noise filter: None off, Some(None) sigma estimated from the rays
    let mut denoise: Option<Option<f32>> = None;
    // the neural noise filter (Intel Open Image Denoise)
    let mut denoise_ai = false;
    let (mut swarm, mut units): (Option<String>, Option<usize>) = (None, None);
    let mut args = argv.iter().peekable();
    while let Some(a) = args.next() {
        if a == "--denoise-ai" {
            denoise_ai = true;
            continue;
        }
        if a == "--denoise" {
            let v = args.peek().and_then(|v| v.trim().parse::<f32>().ok());
            if v.is_some() {
                args.next();
            }
            denoise = Some(v.map(|v| v.clamp(0.0, 255.0)));
            continue;
        }
        let mut val = || args.next().cloned().ok_or_else(|| format!("{a} needs a value"));
        let f = |v: String| v.trim().parse::<f64>().map_err(|_| format!("bad value for {a}"));
        match a.as_str() {
            "-h" | "--help" => {
                print!("{MC_USAGE}");
                return Ok(());
            }
            "-o" | "--output" => out = Some(val()?),
            "--rays" => rays = Some(f(val()?)?.max(1.0)),
            "--passes" => passes = Some(f(val()?)?.max(1.0) as u32),
            "--time" => time = Some(f(val()?)?.max(0.0)),
            "--m3c" => m3c = Some(val()?),
            "--swarm" => swarm = Some(val()?),
            "--units" => units = Some(f(val()?)?.max(1.0) as usize),
            "--exposure" => exposure = Some(f(val()?)?.clamp(0.0, 255.0) as u8),
            "--saturation" => saturation = Some(f(val()?)?.clamp(0.0, 127.0) as u8),
            "--scale" => scale = Some(f(val()?)?).filter(|v| *v > 0.0),
            "-s" | "--set" => overrides.push(val()?),
            "-t" | "--threads" => threads = val()?.parse().map_err(|_| "bad --threads value".to_string())?,
            "-q" | "--quiet" => quiet = true,
            "--formulas" => mb3d::formulas::add_formula_dir(val()?.into()),
            "--maps" => mb3d::maps::add_map_dir(val()?.into()),
            s if resume_option(s) => {}
            s if s.starts_with('-') => return Err(unknown_option(s, MC_USAGE, "mb3d montecarlo --help")),
            s => file = Some(s.to_string()),
        }
    }
    let file = file.ok_or_else(|| format!("no parameter file given\n\n{MC_USAGE}"))?;
    args_read();
    if denoise_ai && denoise.is_some() {
        return Err(usage_err("--denoise and --denoise-ai are two noise filters: one of them"));
    }
    if denoise_ai {
        ai_denoise_check()?;
    }
    let path = std::path::Path::new(&file);
    let is_m3c = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("m3c"));
    // what the render starts from besides the scene (its checkpoint's key)
    let mut start = String::new();
    let (mut scene, mut img) = if is_m3c {
        let data = std::fs::read(path).map_err(|e| input_err(format!("{file}: {e}")))?;
        start = mb3d::mc::McCheckpoint::m3c_start(&data);
        let (f, img) = mb3d::mc::read_m3c(&data).map_err(input_err)?;
        if !quiet {
            for n in &f.warnings {
                mb3d::elog!("  note: {n}");
            }
        }
        let sc = if overrides.is_empty() { f.scene } else { f.scene.apply(&overrides.join("\n")).map_err(input_err)? };
        if scale.is_some() {
            return Err(usage_err("--scale cannot be used when continuing a .m3c file"));
        }
        (sc, Some(img))
    } else {
        let mut sc = load_for_export(&file, &overrides, quiet)?;
        if let Some(f) = scale {
            sc.scale_image(f);
        }
        (sc, None)
    };
    if let Some(e) = exposure {
        scene.mc.contrast = e;
    }
    if let Some(s) = saturation {
        scene.mc.saturation = s;
    }
    let mut img = img.take().unwrap_or_else(|| mb3d::mc::McImage::new(scene.width as usize, scene.height as usize));
    let out = out.unwrap_or_else(|| path.with_extension("png").file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "mc.png".into()));
    if out == "-" {
        // (the picture is written again after every pass)
        return Err(usage_err("montecarlo writes its picture after every pass: give a file name, not -"));
    }
    let target =if rays.is_none() && passes.is_none() && time.is_none() { Some(64.0) } else { rays };
    if !quiet {
        let m = &scene.mc;
        mb3d::elog!(
            "monte carlo: {}x{}, ambient depth {}, reflections {}{}, until {}",
            scene.width,
            scene.height,
            m.depth,
            if m.reflections { format!("on (depth {})", m.reflection_depth) } else { "off".into() },
            if m.reflections && m.transparency { ", transparency" } else { "" },
            [
                target.map(|r| format!("{r} rays/pixel")),
                passes.map(|p| format!("{p} passes")),
                time.map(|t| format!("{t} s")),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" or ")
        );
    }
    let t0 = Instant::now();
    let mut start_passes = img.passes;
    // (the swarm's blocks are not kept: the job's units are)
    let ck = if swarm.is_none() { mb3d::mc::McCheckpoint::open(&scene, img.seed_salt, &start, &ck_name(&out), resume_policy()) } else { None };
    if let Some(c) = &ck {
        if c.store().resumed() > 0 && c.restore(&mut img) {
            // (the passes counted from where the first run began)
            start_passes = c.store().value("start_passes").and_then(|v| v.parse().ok()).unwrap_or(start_passes);
            if !quiet {
                mb3d::elog!("  continuing an unfinished render: {} passes{} were done (--fresh starts again)", img.passes, if c.partial_rows() > 0 { format!(" and {} rows of the next", c.partial_rows()) } else { String::new() });
            }
        } else {
            c.store().set_value("start_passes", &start_passes.to_string());
            c.start(&img);
        }
    }
    let mut reached = false;
    let write_picture = |img: &mb3d::mc::McImage| -> Result<(), String> {
        let mut rgb = if denoise_ai { ai_denoised(img, &scene)? } else { mb3d::mc::paint(img, &scene.mc, scene.lighting.gamma) };
        if let (false, Some(sigma)) = (denoise_ai, denoise) {
            let sigma = sigma.unwrap_or_else(|| mb3d::mc::noise_sigma(img));
            let n = if threads > 0 { threads } else { std::thread::available_parallelism().map_or(4, |n| n.get()) };
            rgb = mb3d::denoise::dct_denoise(&rgb, img.width, img.height, sigma, n);
        }
        mb3d::finish::apply_rgb8(&mut rgb, img.width, img.height, scene.finish_for_camera().as_ref());
        write_png(&out, &scene, img.width, img.height, &rgb)
    };
    if let Some(dir) = &swarm {
        if is_m3c {
            return Err(usage_err("--swarm renders a parameter file, not a continued .m3c file"));
        }
        let dir = std::path::Path::new(dir);
        let units = units.unwrap_or_else(|| mb3d::swarm::suggested_units(dir));
        let rays_per_unit = (target.unwrap_or(64.0) / units as f64).max(1.0);
        if !quiet {
            mb3d::elog!("swarm: {units} blocks of {rays_per_unit:.1} rays/pixel each, in {}", dir.display());
        }
        let ropts = mb3d::swarm::RunOptions { threads, quiet, resume: resume_policy(), ..Default::default() };
        let merged = mb3d::swarm::run_montecarlo(dir, &scene, units, rays_per_unit, passes.unwrap_or(0), time.unwrap_or(0.0), &ropts, &|st| {
            if !quiet {
                mb3d::elog!("  {st}");
            }
        })?;
        write_picture(&merged)?;
        if let Some(m) = &m3c {
            std::fs::write(m, mb3d::mc::write_m3c(&scene, &merged)).map_err(|e| output_err(m, e))?;
        }
        if !quiet {
            mb3d::elog!("wrote {out}: {:.1} rays/pixel from {units} blocks, {}", merged.stats().avg_rays, fmt_dur(t0.elapsed().as_secs_f64()));
        }
        return Ok(());
    }
    let mut items = ItemsLeft::default();
    let rays0 = img.stats().avg_rays;
    loop {
        let st = img.stats();
        if let Some(r) = target {
            if !st.zero_counts && st.avg_rays >= r {
                reached = true;
                break;
            }
        }
        if passes.is_some_and(|p| img.passes - start_passes >= p) {
            reached = true;
            break;
        }
        if time.is_some_and(|t| t0.elapsed().as_secs_f64() >= t) {
            break;
        }
        let tty = std::io::IsTerminal::is_terminal(&std::io::stderr());
        let cr = if tty { "\r" } else { "" };
        // the time left: the pass at its pace blended with the passes
        // before, and the passes the target still needs (or its time)
        let after = passes_after(passes, img.passes - start_passes, target, rays0, st.avg_rays);
        let deadline = time.map(|t| t0 + std::time::Duration::from_secs_f64(t));
        let pass_t0 = Instant::now();
        let progress = |d: usize, n: usize| {
            if !quiet && tty && (d % 8 == 0 || d == n) {
                let f = d as f64 / n.max(1) as f64;
                let left = after.and_then(|a| item_left(&items, f, pass_t0.elapsed().as_secs_f64(), a));
                let until = deadline.map(|d| d.saturating_duration_since(Instant::now()).as_secs_f64());
                let left = match (left, until) {
                    (Some(l), Some(u)) => Some(l.min(u)),
                    (l, u) => l.or(u),
                };
                let left = left.map(|l| format!(" · {}", left_str(l))).unwrap_or_default();
                eprint!("\r  pass {:3}: {:5.1} %{left}          ", img_passes_hint(), 100.0 * f);
            }
        };
        PASS_HINT.store(img.passes + 1, std::sync::atomic::Ordering::Relaxed);
        let cancel = || deadline.is_some_and(|d| Instant::now() > d);
        match mb3d::mc::pass_with(&scene, &mut img, threads, &progress, &cancel, None, ck.as_ref(), None) {
            Ok(()) => {}
            Err(e) if e == "cancelled" => {
                if !quiet {
                    mb3d::elog!("{cr}  time limit reached during pass {}", img.passes + 1);
                }
            }
            Err(e) => return Err(e),
        }
        items.done(pass_t0.elapsed().as_secs_f64());
        let st = img.stats();
        if !quiet && img.passes == start_passes + 1 {
            mb3d::elog!("{cr}  calculated on: {}", mb3d::mc::last_status());
        }
        if !quiet {
            // (the passes to come, from the rays this one brought)
            let done = img.passes - start_passes;
            let ended = target.is_some_and(|r| st.avg_rays >= r) || passes.is_some_and(|p| done >= p);
            let more = passes_after(passes, done, target, rays0, st.avg_rays).filter(|_| !ended).map(|n| n + 1);
            let left = more.zip(items.per_item()).map(|(n, p)| format!(" · {}", left_str(p * n as f64))).unwrap_or_default();
            mb3d::elog!(
                "{cr}  pass {:3}: {:6.1} rays/pixel (max {}), noise {:.4}, {}{left}",
                img.passes,
                st.avg_rays,
                st.max_rays,
                st.avg_noise,
                fmt_dur(img.seconds)
            );
        }
        write_picture(&img)?;
        if let Some(m) = &m3c {
            std::fs::write(m, mb3d::mc::write_m3c(&scene, &img)).map_err(|e| output_err(&m, e))?;
        }
        if time.is_some_and(|t| t0.elapsed().as_secs_f64() >= t) {
            break;
        }
    }
    // a continued .m3c that already had its rays: its picture (e.g. with
    // another exposure or saturation)
    if img.passes == start_passes {
        if img.stats().avg_rays == 0.0 {
            return Err("no rays calculated (nothing to write)".into());
        }
        write_picture(&img)?;
        if !quiet {
            mb3d::elog!("wrote {out} (no new pass: the target was reached already)");
        }
        // (the checkpoint opened for it holds only the .m3c: not kept)
        if let Some(c) = ck.filter(|c| reached && c.store().resumed() == 0) {
            c.finish();
        }
        return Ok(());
    }
    if !quiet {
        mb3d::elog!("wrote {out}{}", m3c.map(|m| format!(" and {m}")).unwrap_or_default());
    }
    // (a render that ended on its time limit stays: run again, it goes on)
    if let Some(c) = ck.filter(|_| reached) {
        c.finish();
    }
    Ok(())
}

static PASS_HINT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
fn img_passes_hint() -> u32 {
    PASS_HINT.load(std::sync::atomic::Ordering::Relaxed)
}

// ---------------------------------------------------------------------------
// mb3d swarm

const SWARM_USAGE: &str = "\
mb3d swarm - share rendering between computers through a shared folder

USAGE:
    mb3d swarm worker DIR [OPTIONS]    render what the jobs in the folder have
    mb3d swarm list DIR                who is in the swarm, what the jobs are at

DIR is a folder every computer of the swarm can see: a NAS share, a Windows
or Samba share, a folder of a sync service. The program opens no network
connection itself; the folder does the sharing. A job is made by rendering
with --swarm DIR: mb3d animate --swarm DIR ..., mb3d batch --swarm DIR ...,
mb3d montecarlo --swarm DIR .... The computer that made the job renders
too, collects the results, and removes the job.

OPTIONS of worker:
        --name <NAME>        How this computer is listed (default: its host name)
    -t, --threads <N>        Number of threads (default: all cores)
        --once               Render the current jobs and exit
    -q, --quiet              No progress output
";

fn swarm_cmd(argv: &[String]) -> Result<(), String> {
    let (mut name, mut threads, mut once, mut quiet) = (String::new(), 0usize, false, false);
    let mut words: Vec<String> = Vec::new();
    let mut args = argv.iter();
    while let Some(a) = args.next() {
        let mut val = || args.next().cloned().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            "-h" | "--help" => {
                print!("{SWARM_USAGE}");
                return Ok(());
            }
            "--name" => name = val()?,
            "-t" | "--threads" => threads = val()?.parse().map_err(|_| "bad --threads value".to_string())?,
            "--once" => once = true,
            "-q" | "--quiet" => quiet = true,
            "--formulas" => mb3d::formulas::add_formula_dir(val()?.into()),
            "--maps" => mb3d::maps::add_map_dir(val()?.into()),
            s if s.starts_with('-') => return Err(unknown_option(s, SWARM_USAGE, "mb3d swarm --help")),
            s => words.push(s.to_string()),
        }
    }
    args_read();
    let dir = words.get(1).map(std::path::Path::new);
    match (words.first().map(|s| s.as_str()), dir) {
        (Some("worker"), Some(dir)) => mb3d::swarm::worker(dir, &name, threads, once, quiet),
        (Some("list") | Some("status"), Some(dir)) => {
            print!("{}", mb3d::swarm::status_text(dir));
            Ok(())
        }
        _ => Err(usage_err(&format!("say what to do and the swarm folder\n\n{SWARM_USAGE}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_with_equals_and_unknown_ones() {
        let a = |v: &[&str]| split_equals(v.iter().map(|s| s.to_string()));
        assert_eq!(a(&["--width=800", "-H", "600", "--set=iterations = 33", "scene.m3p", "-o", "a=b.png"]), ["--width", "800", "-H", "600", "--set", "iterations = 33", "scene.m3p", "-o", "a=b.png"]);
        // not an option name: kept as it is
        assert_eq!(a(&["--=x", "--a b=c"]), ["--=x", "--a b=c"]);
        assert_eq!(nearest_option("--widht", USAGE).as_deref(), Some("--width"));
        assert_eq!(nearest_option("--iterations=5", USAGE).as_deref(), Some("--iterations"));
        assert_eq!(nearest_option("--transp", USAGE).as_deref(), Some("--transparent"));
        assert_eq!(nearest_option("--zzzzzzzz", USAGE), None);
        let e = unknown_option("--widht", USAGE, "mb3d --help");
        assert_eq!(e, "unknown option --widht (did you mean --width?); mb3d --help lists the options");
        assert!(!e.contains('\n'));
    }

    #[test]
    fn time_left_of_the_items() {
        assert_eq!(left_str(0.0), "a few seconds left");
        assert_eq!(left_str(150.0), "2 min 30 s left");
        assert_eq!(left_str(449.0), "about 7 min left");
        assert_eq!(left_str(4800.0), "about 1 h 20 min left");
        // the first item, half done after 10 s: 10 more and two like it
        let mut it = ItemsLeft::default();
        assert_eq!(item_left(&it, 0.5, 10.0, 2), Some(50.0));
        assert_eq!(item_left(&it, 0.0, 0.0, 2), None);
        it.done(20.0);
        assert_eq!(it.per_item(), Some(20.0));
        assert_eq!(item_left(&it, 0.0, 0.0, 2), Some(60.0));
        // the passes until 64 rays: 4 a pass so far, 8 there
        assert_eq!(passes_after(None, 2, Some(64.0), 0.0, 8.0), Some(13));
        assert_eq!(passes_after(None, 0, Some(64.0), 0.0, 0.0), None);
        assert_eq!(passes_after(Some(10), 3, None, 0.0, 0.0), Some(6));
        // both: the nearer end
        assert_eq!(passes_after(Some(5), 2, Some(64.0), 0.0, 8.0), Some(2));
        assert_eq!(passes_after(None, 4, Some(64.0), 0.0, 64.0), Some(0));
    }
}
