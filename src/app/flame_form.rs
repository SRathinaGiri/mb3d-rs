//! The MB3D-native Orbit Flame / dIFS Density Flame window.

use super::Mb3d;
use crate::calc::CalcParams;
use crate::density_flame::DensityFlameParams;
use crate::orbit_flame::OrbitFlameParams;
use crate::sync::Locked;
use crate::vcl::{DialogResult, Event, Ui};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const F: &str = "FlameFrm";

#[derive(Clone, Copy)]
enum Mode {
    Orbit,
    Density,
}

struct Finished {
    rgb: Vec<u8>,
    width: usize,
    height: usize,
    detail: String,
    output: Option<PathBuf>,
}

type Outcome = Result<Finished, String>;

pub struct State {
    running: bool,
    first_show: bool,
    progress: Arc<AtomicUsize>,
    total: usize,
    result: Arc<Mutex<Option<Outcome>>>,
    t0: Instant,
}

impl Default for State {
    fn default() -> Self {
        Self {
            running: false,
            first_show: true,
            progress: Arc::new(AtomicUsize::new(0)),
            total: 1,
            result: Arc::new(Mutex::new(None)),
            t0: Instant::now(),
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
        _ if difs => Mode::Density,
        _ => Mode::Orbit,
    }
}

fn enable(ui: &mut Ui, running: bool) {
    for c in [
        "ModeCmb",
        "QualityCmb",
        "WidthEdit",
        "HeightEdit",
        "ExposureEdit",
        "SaturationEdit",
        "ShiftEdit",
        "DepthColorEdit",
        "ThicknessEdit",
        "PreviewBtn",
        "SaveBtn",
    ] {
        ui.set_enabled(F, c, !running);
    }
}

fn start(app: &mut Mb3d, ui: &mut Ui, output: Option<PathBuf>) {
    if app.flame.running {
        return;
    }
    if app.main.calculating {
        ui.show_message(
            "A calculation is already running. Stop it before starting a flame render.",
        );
        return;
    }

    // Read the forms exactly as Calculate 3D does, so unsaved formula and
    // camera changes are included in the flame.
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
        ui.show_message("dIFS Density Flame needs a dIFS shape scene. Choose Auto or Orbit Flame for this formula.");
        return;
    }

    let width = number(ui, "WidthEdit", 640.0, 16.0, 8192.0) as usize;
    let height = number(ui, "HeightEdit", 360.0, 16.0, 8192.0) as usize;
    let quality = ui.item_index(F, "QualityCmb").clamp(0, 2);
    let exposure = number(
        ui,
        "ExposureEdit",
        if difs { 5.0 } else { 3.0 },
        0.05,
        100.0,
    ) as f32;
    let saturation = number(ui, "SaturationEdit", 1.0, 0.0, 4.0) as f32;
    let color_shift = number(ui, "ShiftEdit", 0.0, -3600.0, 3600.0) as f32 / 360.0;
    let depth_color = number(
        ui,
        "DepthColorEdit",
        if difs { 0.16 } else { 0.08 },
        -4.0,
        4.0,
    ) as f32;
    let thickness = ui
        .text(F, "ThicknessEdit")
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(0.0)
        .clamp(0.0, 1.0);

    let (samples, filter) = match (mode, quality) {
        (Mode::Orbit, 0) => (150_000, 1.3),
        (Mode::Orbit, 2) => (3_000_000, 0.65),
        (Mode::Orbit, _) => (750_000, 0.8),
        (Mode::Density, 0) => (250_000, 1.5),
        (Mode::Density, 2) => (8_000_000, 0.9),
        (Mode::Density, _) => (2_000_000, 1.15),
    };

    let state = &mut app.flame;
    state.running = true;
    state.progress = Arc::new(AtomicUsize::new(0));
    state.total = samples;
    state.result = Arc::new(Mutex::new(None));
    state.t0 = Instant::now();
    let progress_value = state.progress.clone();
    let result = state.result.clone();
    let waker = ui.waker();
    enable(ui, true);
    ui.cm(F, "ProgressBar").position = 0;
    ui.set_caption(F, "StatusLabel", "Rendering flame in the background...");

    std::thread::spawn(move || {
        let progress = |done: usize, _total: usize| {
            progress_value.store(done, Ordering::Relaxed);
            super::util::wake(&waker);
        };
        let rendered = match mode {
            Mode::Orbit => {
                let opt = OrbitFlameParams {
                    width,
                    height,
                    samples,
                    exposure,
                    color_shift,
                    depth_color,
                    saturation,
                    filter,
                    ..Default::default()
                };
                crate::orbit_flame::render(&scene, &opt, &progress).map(|image| Finished {
                    width: image.width,
                    height: image.height,
                    rgb: image.rgb,
                    detail: format!("Orbit Flame: {} plotted points", image.plotted),
                    output,
                })
            }
            Mode::Density => {
                let opt = DensityFlameParams {
                    width,
                    height,
                    samples,
                    thickness,
                    exposure,
                    color_shift,
                    depth_color,
                    saturation,
                    filter,
                    ..Default::default()
                };
                crate::density_flame::render(&scene, &opt, &progress).map(|image| Finished {
                    width: image.width,
                    height: image.height,
                    rgb: image.rgb,
                    detail: format!(
                        "dIFS Density Flame: {} accepted samples, thickness {:.6}",
                        image.accepted, image.thickness
                    ),
                    output,
                })
            }
        };
        *result.locked() = Some(rendered);
        super::util::wake(&waker);
    });
}

pub fn idle(app: &mut Mb3d, ui: &mut Ui) {
    if !app.flame.running {
        return;
    }
    let done = app.flame.progress.load(Ordering::Relaxed);
    let total = app.flame.total.max(1);
    ui.cm(F, "ProgressBar").position = (done.min(total) * 1000 / total) as i64;
    let Some(result) = app.flame.result.locked().take() else {
        return;
    };

    app.flame.running = false;
    enable(ui, false);
    match result {
        Ok(image) => {
            let elapsed = app.flame.t0.elapsed().as_secs_f64();
            let save_result = image.output.as_ref().map(|path| {
                crate::png::write_rgb(
                    &path.to_string_lossy(),
                    image.width,
                    image.height,
                    &image.rgb,
                )
                .map(|()| path.display().to_string())
                .map_err(|e| format!("{}: {e}", path.display()))
            });
            app.eng
                .set_rgb(image.rgb, image.width, image.height, "Flame");
            ui.cm(F, "ProgressBar").position = 1000;
            let mut message = format!("{} in {:.1} s", image.detail, elapsed);
            match save_result {
                Some(Ok(path)) => message.push_str(&format!("; saved to {path}")),
                Some(Err(e)) => {
                    ui.set_caption(F, "StatusLabel", &message);
                    app.notify(ui, &message);
                    ui.show_message(&e);
                    return;
                }
                None => {}
            }
            ui.set_caption(F, "StatusLabel", &message);
            app.notify(ui, &message);
        }
        Err(e) => {
            ui.cm(F, "ProgressBar").position = 0;
            ui.set_caption(F, "StatusLabel", "Flame render failed.");
            app.notify(ui, &format!("Flame render failed: {e}"));
            ui.show_message(&e);
        }
    }
}

pub fn event(app: &mut Mb3d, ui: &mut Ui, e: &Event) {
    match e.handler.as_str() {
        "FormShow" => {
            if app.flame.first_show {
                app.flame.first_show = false;
                ui.set_item_index(F, "ModeCmb", 0);
                ui.set_item_index(F, "QualityCmb", 0);
                let width = 640usize.min(app.scene.width.max(16) as usize);
                let height = ((width as f64 * app.scene.height.max(1) as f64
                    / app.scene.width.max(1) as f64)
                    .round() as usize)
                    .max(16);
                ui.set_text(F, "WidthEdit", &width.to_string());
                ui.set_text(F, "HeightEdit", &height.to_string());
            }
            enable(ui, app.flame.running);
        }
        "PreviewBtnClick" => start(app, ui, None),
        "SaveBtnClick" => {
            let options = crate::vcl::dialogs::FileOptions {
                filter: "PNG image|*.png".into(),
                initial_dir: Some(app.ini.dir(super::ini::DIR_IMG)),
                file_name: format!(
                    "{}_flame.png",
                    if app.title.is_empty() {
                        "mb3d"
                    } else {
                        &app.title
                    }
                ),
                default_ext: "png".into(),
                ..Default::default()
            };
            ui.save_dialog("flame:save", &options);
        }
        "CloseBtnClick" => ui.hide(F),
        _ => {}
    }
}

pub fn dialog(app: &mut Mb3d, ui: &mut Ui, what: &str, result: &DialogResult) {
    if let ("save", DialogResult::File(Some(path))) = (what, result) {
        let mut path = path.clone();
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        {
            path.set_extension("png");
        }
        start(app, ui, Some(path));
    }
}
