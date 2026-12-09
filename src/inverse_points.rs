//! Experimental inverse-map point rendering.
//!
//! This is deliberately table driven.  A custom MB3D formula is executable
//! machine code; its inverse branches cannot be derived safely at run time.
//! Every entry here therefore names the formula and the parameter subset it
//! understands, and its generated points are checked with MB3D's forward
//! distance estimator before they are drawn.

use crate::calc::{CalcParams, Marcher};
use crate::glow_common::{run, SplitMix64, Work};
use crate::math::{dot, normalise_matrix_to};
use crate::orbit_trails::{blur, palette, splat_filtered, GlowCamera};
use crate::scene::Scene;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct InversePointsParams {
    pub width: usize,
    pub height: usize,
    pub samples: usize,
    pub seed: u64,
    pub exposure: f32,
    pub glow: f32,
    pub color_shift: f32,
    pub depth_color: f32,
    pub saturation: f32,
    pub filter: f32,
    pub threads: usize,
    pub cancel: Option<Arc<AtomicBool>>,
}

impl Default for InversePointsParams {
    fn default() -> Self {
        Self {
            width: 960,
            height: 540,
            samples: 1_000_000,
            seed: 1,
            exposure: 3.0,
            glow: 1.0,
            color_shift: 0.0,
            depth_color: 0.08,
            saturation: 1.0,
            filter: 0.8,
            threads: 0,
            cancel: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct InversePointsImage {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
    pub accepted: usize,
    pub rejected: usize,
    pub formula: &'static str,
}

#[derive(Clone, Copy, Debug)]
struct Menger {
    input_scale: f64,
    input_add: [f64; 3],
    extent: f64,
    tolerance: f64,
}

#[derive(Clone, Copy)]
struct Geometry {
    axes: [[f64; 3]; 3],
    camera: GlowCamera,
    half_x: f64,
    half_y: f64,
    half_z: f64,
}

struct WorkerResult {
    density: Vec<f32>,
    colour: Vec<[f32; 3]>,
    accepted: usize,
    rejected: usize,
}

/// Whether this scene has an inverse entry.  The error is suitable for the
/// experimental GUI: unsupported scenes must use Orbit trails or glow shell.
pub fn supported(scene: &Scene) -> Result<&'static str, String> {
    let active: Vec<_> = scene.formulas.iter().filter(|f| f.iterations > 0).collect();
    if active.len() != 1 {
        return Err("Inverse points currently supports one active formula only; use Orbit trails or dIFS glow shell for hybrids".into());
    }
    let f = &active[0].formula;
    if !f.name().eq_ignore_ascii_case("NewMengerIFS") {
        return Err(format!(
            "Inverse points has no verified inverse table for '{}'; currently supported: NewMengerIFS",
            f.name()
        ));
    }
    let options = f.options();
    require(&options, "MengerScale", 3.0)?;
    require(&options, "MengerDivisor", 3.0)?;
    require(&options, "MengerReCenter", 1.5)?;
    require(&options, "XOff", 0.0)?;
    require(&options, "YOff", 0.0)?;
    require(&options, "ZOff", 0.0)?;
    require(&options, "Rotation X", 0.0)?;
    require(&options, "Rotation Y", 0.0)?;
    require(&options, "Rotation Z", 0.0)?;
    require(&options, "Apply scale+add", 1.0)?;
    let scale = option(&options, "Scale").ok_or("NewMengerIFS has no Scale option")?;
    if !scale.is_finite() || scale.abs() < 1e-12 {
        return Err("NewMengerIFS Scale must be a non-zero finite number".into());
    }
    Ok("NewMengerIFS")
}

/// Render a verified inverse-branch point cloud for a supported scene.
pub fn render(
    scene: &Scene,
    opt: &InversePointsParams,
    progress: &impl Fn(usize, usize),
) -> Result<InversePointsImage, String> {
    let formula = supported(scene)?;
    if opt.width < 2 || opt.height < 2 {
        return Err("inverse points size must be at least 2x2".into());
    }
    if opt.samples == 0 {
        return Err("inverse points needs at least one sample".into());
    }
    let pixels = opt
        .width
        .checked_mul(opt.height)
        .ok_or("inverse points image is too large")?;
    if pixels > 40_000_000 {
        return Err("inverse points image is too large (use at most 40 million pixels)".into());
    }
    let calc = CalcParams::new(scene)?;
    let mut menger = menger_options(scene)?;
    let axes = normalise_matrix_to(1.0, &scene.vgrads);
    let aspect = opt.width as f64 / opt.height as f64;
    let half_y = 1.1 / scene.zoom.max(1e-30);
    let geom = Geometry {
        axes,
        camera: GlowCamera::new(scene, opt.width, opt.height, axes),
        half_x: half_y * aspect,
        half_y,
        half_z: half_y,
    };
    characterize(&calc, &mut menger, opt.seed, 0, 100, progress)?;

    let threads = if opt.threads == 0 {
        std::thread::available_parallelism().map_or(4, |n| n.get())
    } else {
        opt.threads
    }
    .clamp(1, 32)
    .min((80_000_000 / pixels).max(1))
    .min((opt.samples / 2_000).max(1));
    let parts = run(
        threads,
        opt.samples,
        (100, 1000),
        opt.cancel.as_deref(),
        progress,
        |worker_index, work| {
            let count = opt.samples / threads + usize::from(worker_index < opt.samples % threads);
            render_worker(scene, &calc, opt, geom, menger, count, worker_index, work)
        },
    )?;
    let mut parts = parts.into_iter();
    let mut result = parts.next().ok_or("no inverse-points workers")?;
    for part in parts {
        merge(&mut result, part);
    }
    progress(1000, 1000);
    if result.accepted == 0 {
        return Err(
            "the inverse table produced no points on the MB3D surface; use dIFS glow shell".into(),
        );
    }
    let checked = result.accepted + result.rejected;
    if result.accepted * 20 < checked {
        return Err(format!(
            "the inverse table failed forward validation ({} of {} points matched); use dIFS glow shell",
            result.accepted, checked
        ));
    }
    let rgb = tone_map(&result.density, &result.colour, opt, pixels)?;
    Ok(InversePointsImage {
        width: opt.width,
        height: opt.height,
        rgb,
        accepted: result.accepted,
        rejected: result.rejected,
        formula,
    })
}

fn menger_options(scene: &Scene) -> Result<Menger, String> {
    let formula = &scene
        .formulas
        .iter()
        .find(|f| f.iterations > 0)
        .ok_or("no active formula")?
        .formula;
    let options = formula.options();
    let input_scale = option(&options, "Scale").ok_or("NewMengerIFS has no Scale option")?;
    Ok(Menger {
        input_scale,
        input_add: [
            option(&options, "X add").unwrap_or(0.0),
            option(&options, "Y add").unwrap_or(0.0),
            option(&options, "Z add").unwrap_or(0.0),
        ],
        extent: 1.0,
        tolerance: 0.0,
    })
}

fn normal(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn option(options: &[(String, f64)], name: &str) -> Option<f64> {
    let wanted = normal(name);
    options
        .iter()
        .find(|(n, _)| normal(n) == wanted)
        .map(|(_, v)| *v)
}

fn require(options: &[(String, f64)], name: &str, expected: f64) -> Result<(), String> {
    let value =
        option(options, name).ok_or_else(|| format!("NewMengerIFS has no {name} option"))?;
    if (value - expected).abs() > 1e-9 {
        return Err(format!(
            "Inverse points does not yet support NewMengerIFS {name}={value} (expected {expected})"
        ));
    }
    Ok(())
}

const OFFSETS: [[i8; 3]; 20] = make_offsets();

const fn make_offsets() -> [[i8; 3]; 20] {
    let mut out = [[0; 3]; 20];
    let mut n = 0;
    let mut x = -1;
    while x <= 1 {
        let mut y = -1;
        while y <= 1 {
            let mut z = -1;
            while z <= 1 {
                let zeros = (x == 0) as usize + (y == 0) as usize + (z == 0) as usize;
                if zeros <= 1 {
                    out[n] = [x, y, z];
                    n += 1;
                }
                z += 1;
            }
            y += 1;
        }
        x += 1;
    }
    out
}

fn jump(p: &mut [f64; 3], branch: usize) {
    let o = OFFSETS[branch];
    for k in 0..3 {
        p[k] = (p[k] + 2.0 * o[k] as f64) / 3.0;
    }
}

fn world(p: [f64; 3], m: Menger) -> [f64; 3] {
    let mut q = [0.0; 3];
    for k in 0..3 {
        q[k] = (p[k] * m.extent - m.input_add[k]) / m.input_scale;
    }
    q
}

/// The verified NewMengerIFS entry uses the canonical Menger cube [-1, 1].
/// Measure numerical noise at that known normalization to choose a strict
/// validation tolerance.  Do not infer scale by minimizing the DE: dIFS
/// estimators also return zero inside the solid, making that ambiguous.
fn characterize(
    calc: &CalcParams,
    m: &mut Menger,
    seed: u64,
    from: usize,
    to: usize,
    progress: &impl Fn(usize, usize),
) -> Result<(), String> {
    let mut cloud = Vec::with_capacity(2048);
    let mut rng = SplitMix64(seed ^ 0xA0761D6478BD642F);
    let mut p = [0.0; 3];
    for i in 0..2068 {
        jump(&mut p, (rng.next() as usize) % OFFSETS.len());
        if i >= 20 {
            cloud.push(p);
        }
    }
    crate::calc::statistics_off(true);
    let mut marcher = Marcher::new(calc, seed as i32);
    let mut distances = Vec::with_capacity(cloud.len());
    for (i, &point) in cloud.iter().enumerate() {
        let d = (marcher.de_at_point(world(point, *m), false) * calc.step_width).abs();
        if d.is_finite() {
            distances.push(d);
        }
        if i % 64 == 63 {
            progress(from + (to - from) * (i + 1) / cloud.len(), 1000);
        }
    }
    crate::calc::statistics_off(false);
    distances.sort_unstable_by(f64::total_cmp);
    if distances.is_empty() {
        return Err(
            "could not validate NewMengerIFS inverse points with the distance estimator".into(),
        );
    }
    let near_max = distances[distances.len() * 99 / 100];
    m.tolerance = (near_max * 4.0)
        .max(calc.step_width.abs() * 1e-7)
        .max(1e-12);
    progress(to, 1000);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn render_worker(
    scene: &Scene,
    calc: &CalcParams,
    opt: &InversePointsParams,
    geom: Geometry,
    menger: Menger,
    samples: usize,
    worker_index: usize,
    work_counter: &Work,
) -> Result<WorkerResult, String> {
    let pixels = opt.width * opt.height;
    let mut out = WorkerResult {
        density: vec![0.0; pixels],
        colour: vec![[0.0; 3]; pixels],
        accepted: 0,
        rejected: 0,
    };
    let mut rng = SplitMix64(opt.seed ^ (worker_index as u64 + 1).wrapping_mul(0xD1B54A32D192ED03));
    let mut marcher = Marcher::new(calc, (opt.seed as usize ^ worker_index) as i32);
    let mut p = [0.0; 3];
    let mut colour_phase = 0.0f32;
    let mut reported = 0usize;
    crate::calc::statistics_off(true);
    for i in 0..samples + 20 {
        let branch = (rng.next() as usize) % OFFSETS.len();
        jump(&mut p, branch);
        colour_phase = (colour_phase + branch as f32 / (OFFSETS.len() - 1) as f32) * 0.5;
        if i < 20 {
            continue;
        }
        if i - 20 - reported == 255 {
            if let Err(e) = work_counter.tick(256) {
                crate::calc::statistics_off(false);
                return Err(e);
            }
            reported += 256;
        }
        let pos = world(p, menger);
        let de = (marcher.de_at_point(pos, true) * calc.step_width).abs();
        if !de.is_finite() || de > menger.tolerance {
            out.rejected += 1;
            continue;
        }
        let Some((x, y)) = geom.camera.project(pos, geom.half_x, geom.half_y) else {
            continue;
        };
        if x < 0.0 || x >= opt.width as f64 || y < 0.0 || y >= opt.height as f64 {
            continue;
        }
        let relative = [
            pos[0] - scene.mid[0],
            pos[1] - scene.mid[1],
            pos[2] - scene.mid[2],
        ];
        let phase = (colour_phase
            + opt.color_shift
            + opt.depth_color * (dot(&relative, &geom.axes[2]) / geom.half_z) as f32)
            .rem_euclid(1.0);
        let col = palette(scene, phase);
        splat_filtered(
            &mut out.density,
            &mut out.colour,
            opt.width,
            opt.height,
            x,
            y,
            1.0,
            col,
            opt.filter,
        );
        out.accepted += 1;
    }
    crate::calc::statistics_off(false);
    work_counter.tick(samples - reported)?;
    Ok(out)
}

fn merge(to: &mut WorkerResult, from: WorkerResult) {
    for (a, b) in to.density.iter_mut().zip(from.density) {
        *a += b;
    }
    for (a, b) in to.colour.iter_mut().zip(from.colour) {
        for k in 0..3 {
            a[k] += b[k];
        }
    }
    to.accepted += from.accepted;
    to.rejected += from.rejected;
}

fn tone_map(
    density: &[f32],
    colour: &[[f32; 3]],
    opt: &InversePointsParams,
    pixels: usize,
) -> Result<Vec<u8>, String> {
    let max_density = density.iter().copied().fold(0.0f32, f32::max);
    if max_density <= 0.0 {
        return Err(
            "no validated inverse points crossed this view; change the view or use dIFS glow shell"
                .into(),
        );
    }
    let exposure = opt.exposure.max(0.001);
    let scale_log = (1.0 + max_density * exposure).ln().recip();
    let mut linear = vec![[0.0f32; 3]; pixels];
    for i in 0..pixels {
        let d = density[i];
        if d <= 0.0 {
            continue;
        }
        let light = ((1.0 + d * exposure).ln() * scale_log).powf(0.72);
        let luma = (colour[i][0] * 0.2126 + colour[i][1] * 0.7152 + colour[i][2] * 0.0722) / d;
        for k in 0..3 {
            let average = colour[i][k] / d;
            linear[i][k] = (luma + (average - luma) * opt.saturation.clamp(0.0, 3.0)) * light;
        }
    }
    let glow = blur(&linear, opt.width, opt.height);
    let mut rgb = vec![0u8; pixels * 3];
    for i in 0..pixels {
        for k in 0..3 {
            let v = (linear[i][k] + glow[i][k] * 0.28 * opt.glow.clamp(0.0, 5.0)).clamp(0.0, 1.0);
            rgb[i * 3 + k] = (v.powf(1.0 / 2.2) * 255.0 + 0.5) as u8;
        }
    }
    Ok(rgb)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menger_has_twenty_unique_branches() {
        let mut v = OFFSETS.to_vec();
        v.sort_unstable();
        v.dedup();
        assert_eq!(v.len(), 20);
        assert!(v.iter().all(|o| o.iter().filter(|&&x| x == 0).count() <= 1));
    }

    #[test]
    fn menger_chaos_stays_in_its_canonical_cube() {
        let mut p = [0.0; 3];
        for i in 0..10_000 {
            jump(&mut p, i % OFFSETS.len());
            assert!(p.iter().all(|x| x.abs() <= 1.0 + 1e-12));
        }
    }

    #[test]
    fn option_names_ignore_spaces_and_case() {
        let o = vec![("Menger ReCenter".to_string(), 1.5)];
        assert_eq!(option(&o, "mengerrecenter"), Some(1.5));
    }
}
