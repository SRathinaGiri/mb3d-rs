//! The Glow points window (Orbit trails / dIFS glow shell / inverse points).
//!
//! The picture is rendered on a thread of its own and shown in the window's
//! own picture: the main window's picture (and its G-buffer, which lighting
//! changes, saving an .m3i and the later passes need) stays as it was, and
//! a calculation in the main window may run at the same time.

use super::Mb3d;
use crate::calc::CalcParams;
use crate::glow_shell::{GlowShellParams, DepthOcclusion};
use crate::inverse_points::InversePointsParams;
use crate::orbit_trails::OrbitTrailsParams;
use crate::sync::Locked;
use crate::vcl::bitmap::Bitmap;
use crate::vcl::lang::{tr, trf};
use crate::vcl::{DialogResult, Event, Ui};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const F: &str = "GlowFrm";

#[derive(Clone, Copy)]
enum Mode {
    Orbit,
    Density,
    Inverse,
}

impl Mode {
    fn name(self) -> String {
        tr(match self {
            Mode::Orbit => "@MB:OrbitTrails",
            Mode::Density => "@MB:DIFSGlowShell",
            Mode::Inverse => return "Inverse Menger points".into(),
        })
    }
}

/// A rendered glow picture (both eyes side by side for stereo).
struct Picture {
    rgb: Vec<u8>,
    width: usize,
    height: usize,
}

struct Finished {
    picture: Picture,
    points: u64,
}

type Outcome = Result<Finished, String>;

pub struct State {
    running: bool,
    first_show: bool,
    /// Progress of the running render: thousandths per eye.
    progress: Arc<AtomicUsize>,
    eyes: usize,
    cancel: Arc<AtomicBool>,
    result: Arc<Mutex<Option<Outcome>>>,
    t0: Instant,
    mode: Mode,
    stereo: bool,
    /// The last finished picture, which Save writes.
    last: Option<Picture>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            running: false,
            first_show: true,
            progress: Arc::new(AtomicUsize::new(0)),
            eyes: 1,
            cancel: Arc::new(AtomicBool::new(false)),
            result: Arc::new(Mutex::new(None)),
            t0: Instant::now(),
            mode: Mode::Orbit,
            stereo: false,
            last: None,
        }
    }
}

pub fn open(_app: &mut Mb3d, ui: &mut Ui) {
    ui.show(F);
}

fn number(ui: &Ui, control: &str, default: f64, low: f64, high: f64) -> f64 {
    ui.text(F, control)
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .unwrap_or(default)
        .clamp(low, high)
}

fn selected_mode(ui: &Ui, difs: bool) -> Mode {
    match ui.item_index(F, "ModeCmb") {
        1 => Mode::Orbit,
        2 => Mode::Density,
        3 => Mode::Inverse,
        _ if difs => Mode::Density,
        _ => Mode::Orbit,
    }
}

/// Settings are locked while a picture renders; the Render button turns into
/// Stop, Save needs a finished picture.
fn enable(app: &Mb3d, ui: &mut Ui) {
    let running = app.glow.running;
    for c in [
        "ModeCmb",
        "SamplesEdit",
        "FilterEdit",
        "StereoCheck",
        "WidthEdit",
        "HeightEdit",
        "ExposureEdit",
        "SaturationEdit",
        "GlowEdit",
        "ShiftEdit",
        "DepthColorEdit",
        "ThicknessEdit",
        "OcclusionCmb",
    ] {
        ui.set_enabled(F, c, !running);
    }
    ui.set_caption(F, "PreviewBtn", &tr(if running { "@MB:Stop" } else { "@MB:Render" }));
    ui.set_enabled(F, "SaveBtn", !running && app.glow.last.is_some());
}

fn start(app: &mut Mb3d, ui: &mut Ui) {
    if app.glow.running {
        return;
    }
    // Read the forms exactly as Calculate 3D does, so unsaved formula and
    // camera changes are included in the picture.
    app.make_scene(ui);
    let mut scene = app.scene.clone();
    scene.tiling = None;
    scene.calc_rect = None;
    let difs = match CalcParams::new(&scene) {
        Ok(p) => p.difs,
        Err(e) => {
            ui.show_message(&e);
            return;
        }
    };
    let mode = selected_mode(ui, difs);
    if matches!(mode, Mode::Density) && !difs {
        ui.show_message(&tr("@MB:DIFSGlowShellNeedsADIFS"));
        return;
    }

    let width = number(ui, "WidthEdit", 640.0, 16.0, 8192.0) as usize;
    let height = number(ui, "HeightEdit", 360.0, 16.0, 8192.0) as usize;
    let samples = (number(ui, "SamplesEdit", 1.0, 0.01, 1000.0) * 1_000_000.0).round() as usize;
    let filter = number(ui, "FilterEdit", 1.0, 0.5, 4.0) as f32;
    let stereo = ui.checked(F, "StereoCheck");
    let layout = if ui.checked(super::MAIN, "StereoCrossCheck") {
        crate::render::StereoLayout::Cross
    } else {
        crate::render::StereoLayout::Parallel
    };
    let exposure = number(ui, "ExposureEdit", if difs { 5.0 } else { 3.0 }, 0.05, 100.0) as f32;
    let saturation = number(ui, "SaturationEdit", 1.0, 0.0, 4.0) as f32;
    let glow = number(ui, "GlowEdit", 1.0, 0.0, 5.0) as f32;
    let color_shift = number(ui, "ShiftEdit", 0.0, -3600.0, 3600.0) as f32 / 360.0;
    let depth_color = number(ui, "DepthColorEdit", if difs { 0.16 } else { 0.08 }, -4.0, 4.0) as f32;
    let thickness = ui
        .text(F, "ThicknessEdit")
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(0.0)
        .clamp(0.0, 1.0);
    let occlusion = match ui.item_index(F, "OcclusionCmb") {
        0 => DepthOcclusion::Transparent,
        2 => DepthOcclusion::Opaque,
        _ => DepthOcclusion::Soft,
    };

    let state = &mut app.glow;
    state.running = true;
    state.mode = mode;
    state.stereo = stereo;
    state.eyes = if stereo { 2 } else { 1 };
    state.progress = Arc::new(AtomicUsize::new(0));
    state.cancel = Arc::new(AtomicBool::new(false));
    state.result = Arc::new(Mutex::new(None));
    state.t0 = Instant::now();
    let progress_value = state.progress.clone();
    let cancel = state.cancel.clone();
    let result = state.result.clone();
    let waker = ui.waker();
    enable(app, ui);
    ui.cm(F, "ProgressBar").position = 0;
    ui.set_caption(F, "StatusLabel", &tr("@MB:Rendering"));

    std::thread::spawn(move || {
        // One eye's picture and its number of drawn points.
        let render_eye = |eye_scene: &crate::scene::Scene, eye: usize| -> Result<(Vec<u8>, u64), String> {
            let progress = |done: usize, total: usize| {
                progress_value.store(eye * 1000 + done * 1000 / total.max(1), Ordering::Relaxed);
                super::util::wake(&waker);
            };
            let cancel = Some(cancel.clone());
            match mode {
                Mode::Orbit => {
                    let opt = OrbitTrailsParams {
                        width,
                        height,
                        samples,
                        exposure,
                        glow,
                        color_shift,
                        depth_color,
                        saturation,
                        filter,
                        cancel,
                        ..Default::default()
                    };
                    crate::orbit_trails::render(eye_scene, &opt, &progress).map(|image| (image.rgb, image.plotted))
                }
                Mode::Density => {
                    let opt = GlowShellParams {
                        width,
                        height,
                        samples,
                        thickness,
                        exposure,
                        glow,
                        color_shift,
                        depth_color,
                        saturation,
                        filter,
                        occlusion,
                        cancel,
                        ..Default::default()
                    };
                    crate::glow_shell::render(eye_scene, &opt, &progress)
                        .map(|image| (image.rgb, image.accepted as u64))
                }
                Mode::Inverse => {
                    let opt = InversePointsParams {
                        width,
                        height,
                        samples,
                        exposure,
                        glow,
                        color_shift,
                        depth_color,
                        saturation,
                        filter,
                        cancel,
                        ..Default::default()
                    };
                    crate::inverse_points::render(eye_scene, &opt, &progress)
                        .map(|image| (image.rgb, image.accepted as u64))
                }
            }
        };
        let rendered: Outcome = (|| {
            if stereo {
                let mut left_scene = scene.clone();
                left_scene.stereo_mode = 4;
                let (left, left_points) = render_eye(&left_scene, 0)?;
                let mut right_scene = scene.clone();
                right_scene.stereo_mode = 3;
                let (right, right_points) = render_eye(&right_scene, 1)?;
                let (rgb, out_width, out_height) = crate::render::compose_stereo(&left, &right, width, height, layout);
                Ok(Finished {
                    picture: Picture { rgb, width: out_width, height: out_height },
                    points: left_points + right_points,
                })
            } else {
                let mut mono_scene = scene;
                mono_scene.stereo_mode = 0;
                render_eye(&mono_scene, 0).map(|(rgb, points)| Finished {
                    picture: Picture { rgb, width, height },
                    points,
                })
            }
        })();
        *result.locked() = Some(rendered);
        super::util::wake(&waker);
    });
}

pub fn idle(app: &mut Mb3d, ui: &mut Ui) {
    if !app.glow.running {
        return;
    }
    let total = 1000 * app.glow.eyes;
    let done = app.glow.progress.load(Ordering::Relaxed).min(total);
    ui.cm(F, "ProgressBar").position = (done * 1000 / total) as i64;
    let Some(result) = app.glow.result.locked().take() else {
        return;
    };
    app.glow.running = false;
    match result {
        Ok(f) => {
            let seconds = format!("{:.1}", app.glow.t0.elapsed().as_secs_f64());
            let p = &f.picture;
            ui.set_picture(F, "Image1", Some(Bitmap::from_rgb(p.width, p.height, &p.rgb)));
            app.glow.last = Some(f.picture);
            ui.cm(F, "ProgressBar").position = 1000;
            let name = app.glow.mode.name();
            let message = if app.glow.stereo {
                trf("@MB:StereoPointsInS", &[&name, &f.points, &seconds])
            } else {
                trf("@MB:PointsInS", &[&name, &f.points, &seconds])
            };
            ui.set_caption(F, "StatusLabel", &message);
        }
        Err(e) if e == crate::glow_common::CANCELLED => {
            ui.cm(F, "ProgressBar").position = 0;
            ui.set_caption(F, "StatusLabel", &tr("@MB:Stopped"));
        }
        Err(e) => {
            ui.cm(F, "ProgressBar").position = 0;
            let message = trf("@MB:GlowPointsRenderFailed", &[&e]);
            ui.set_caption(F, "StatusLabel", &message);
            app.notify(ui, &message);
        }
    }
    enable(app, ui);
}

pub fn event(app: &mut Mb3d, ui: &mut Ui, e: &Event) {
    match e.handler.as_str() {
        "FormShow" => {
            if app.glow.first_show {
                app.glow.first_show = false;
                ui.set_item_index(F, "ModeCmb", 0);
                ui.set_item_index(F, "OcclusionCmb", 1);
                let width = 640usize.min(app.scene.width.max(16) as usize);
                let height = ((width as f64 * app.scene.height.max(1) as f64 / app.scene.width.max(1) as f64).round()
                    as usize)
                    .max(16);
                ui.set_text(F, "WidthEdit", &width.to_string());
                ui.set_text(F, "HeightEdit", &height.to_string());
            }
            enable(app, ui);
        }
        "PreviewBtnClick" => {
            if app.glow.running {
                app.glow.cancel.store(true, Ordering::Relaxed);
            } else {
                start(app, ui);
            }
        }
        "SaveBtnClick" => {
            if app.glow.last.is_none() {
                return;
            }
            let options = crate::vcl::dialogs::FileOptions {
                filter: "PNG|*.png".into(),
                initial_dir: Some(app.ini.dir(super::ini::DIR_IMG)),
                file_name: format!("{}_glow.png", if app.title.is_empty() { "mb3d" } else { &app.title }),
                default_ext: "png".into(),
                ..Default::default()
            };
            ui.save_dialog("glow:save", &options);
        }
        // A picture nobody can see any more is not worth the processor.
        "FormClose" => app.glow.cancel.store(true, Ordering::Relaxed),
        "CloseBtnClick" => {
            app.glow.cancel.store(true, Ordering::Relaxed);
            ui.hide(F);
        }
        _ => {}
    }
}

pub fn dialog(app: &mut Mb3d, ui: &mut Ui, what: &str, result: &DialogResult) {
    let ("save", DialogResult::File(Some(path))) = (what, result) else { return };
    let Some(p) = app.glow.last.as_ref() else { return };
    let mut path = path.clone();
    if !path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("png")) {
        path.set_extension("png");
    }
    match crate::png::write_rgb(&path.to_string_lossy(), p.width, p.height, &p.rgb) {
        Ok(()) => app.notify(ui, &trf("@MB:Saved2", &[&path.display()])),
        Err(e) => ui.show_message(&format!("{}: {e}", path.display())),
    }
}
