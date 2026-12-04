//! Luminous density rendering around dIFS distance-field surfaces.

use crate::calc::{CalcParams, Marcher};
use crate::math::{add, normalise_matrix_to, scale};
use crate::orbit_flame::{blur, palette, splat_filtered, FlameCamera};
use crate::scene::Scene;

#[derive(Clone, Debug)]
pub struct DensityFlameParams {
    pub width: usize,
    pub height: usize,
    pub samples: usize,
    pub seed: u64,
    /// Half-width of the luminous shell as a part of the visible height;
    /// 0 chooses it from a distance probe of the scene.
    pub thickness: f64,
    /// Depth of the sampled box relative to the visible height.
    pub depth: f64,
    pub exposure: f32,
    /// Palette rotation in turns.
    pub color_shift: f32,
    /// Palette movement from the back to the front of the sampled volume.
    pub depth_color: f32,
    pub saturation: f32,
    /// Gaussian reconstruction radius in pixels.
    pub filter: f32,
    /// Discover the surface first, then concentrate samples around it.
    pub adaptive: bool,
    /// CPU workers, 0 = all available cores.
    pub threads: usize,
}

impl Default for DensityFlameParams {
    fn default() -> Self {
        Self {
            width: 960,
            height: 540,
            samples: 2_000_000,
            seed: 1,
            thickness: 0.0,
            depth: 1.0,
            exposure: 5.0,
            color_shift: 0.0,
            depth_color: 0.16,
            saturation: 1.0,
            filter: 1.15,
            adaptive: true,
            threads: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct DensityFlameImage {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
    pub accepted: usize,
    /// Shell half-width as a part of the visible height (also when automatic).
    pub thickness: f64,
}

/// Integrate a soft luminous shell around a dIFS surface through the view.
pub fn render(
    scene: &Scene,
    opt: &DensityFlameParams,
    progress: &impl Fn(usize, usize),
) -> Result<DensityFlameImage, String> {
    if opt.width < 2 || opt.height < 2 {
        return Err("density flame size must be at least 2x2".into());
    }
    if opt.samples == 0 {
        return Err("density flame needs at least one sample".into());
    }
    let calc = CalcParams::new(scene)?;
    if !calc.difs {
        return Err("density flame currently needs a dIFS shape scene".into());
    }
    let pixels = opt
        .width
        .checked_mul(opt.height)
        .ok_or("density flame image is too large")?;
    if pixels > 40_000_000 {
        return Err("density flame image is too large (use at most 40 million pixels)".into());
    }
    let axes = normalise_matrix_to(1.0, &scene.vgrads);
    let aspect = opt.width as f64 / opt.height as f64;
    let half_y = 1.1 / scene.zoom.max(1e-30);
    let half_x = half_y * aspect;
    let half_z = half_y * opt.depth.clamp(0.01, 8.0);
    let mid = scene.mid;
    let shell = if opt.thickness > 0.0 {
        2.0 * half_y * opt.thickness.clamp(1e-5, 1.0)
    } else {
        estimate_shell(&calc, opt, axes, mid, half_x, half_y, half_z)
    }
    .max(1e-12);
    let thickness = shell / (2.0 * half_y);
    let geom = Geometry {
        axes,
        mid,
        camera: FlameCamera::new(scene, opt.width, opt.height, axes),
        half_x,
        half_y,
        half_z,
        shell,
    };
    let threads = if opt.threads == 0 {
        std::thread::available_parallelism().map_or(4, |n| n.get())
    } else {
        opt.threads
    }
    .clamp(1, 32)
    .min((80_000_000 / pixels).max(1));
    let adaptive = opt.adaptive && opt.samples >= 20_000;
    let search = if adaptive {
        (opt.samples / 4).max(10_000).min(opt.samples)
    } else {
        opt.samples
    };
    let mut result = sample_stage(scene, opt, &geom, search, threads, None)?;
    progress(search, opt.samples);
    if adaptive && search < opt.samples && !result.seeds.is_empty() {
        result.seeds.truncate(250_000);
        let local = sample_stage(
            scene,
            opt,
            &geom,
            opt.samples - search,
            threads,
            Some(&result.seeds),
        )?;
        merge(&mut result, local);
    }
    progress(opt.samples, opt.samples);
    let WorkerResult {
        density,
        colour,
        accepted,
        ..
    } = result;

    let max_density = density.iter().copied().fold(0.0f32, f32::max);
    if max_density <= 0.0 {
        return Err("no dIFS density crossed this view; increase --thickness or --samples, or change the view".into());
    }
    let exposure = opt.exposure.max(0.001);
    let scale_log = (1.0 + max_density * exposure).ln().recip();
    let mut linear = vec![[0.0f32; 3]; pixels];
    for i in 0..pixels {
        let d = density[i];
        if d > 0.0 {
            let light = ((1.0 + d * exposure).ln() * scale_log).powf(0.68);
            let luma = (colour[i][0] * 0.2126 + colour[i][1] * 0.7152 + colour[i][2] * 0.0722) / d;
            for k in 0..3 {
                let average = colour[i][k] / d;
                linear[i][k] = (luma + (average - luma) * opt.saturation.clamp(0.0, 3.0)) * light;
            }
        }
    }
    let glow = blur(&linear, opt.width, opt.height);
    let mut rgb = vec![0u8; pixels * 3];
    for i in 0..pixels {
        for k in 0..3 {
            let v = (linear[i][k] + glow[i][k] * 0.5).clamp(0.0, 1.0);
            rgb[i * 3 + k] = (v.powf(1.0 / 2.2) * 255.0 + 0.5) as u8;
        }
    }
    Ok(DensityFlameImage {
        width: opt.width,
        height: opt.height,
        rgb,
        accepted,
        thickness,
    })
}

/// Pick a shell which puts about 1.5% of uniformly sampled points within four
/// shell widths of the surface. This follows the scene's scale: a plain torus
/// gets a broad shell, while a densely recursive dIFS chain gets a thin one.
fn estimate_shell(
    calc: &CalcParams,
    opt: &DensityFlameParams,
    axes: [[f64; 3]; 3],
    mid: [f64; 3],
    half_x: f64,
    half_y: f64,
    half_z: f64,
) -> f64 {
    let probes = (opt.samples / 20).clamp(4_000, 20_000);
    let mut marcher = Marcher::new(calc, opt.seed as i32);
    let mut rng = SplitMix64(opt.seed ^ 0xA0761D6478BD642F);
    let mut distances = Vec::with_capacity(probes);
    crate::calc::statistics_off(true);
    for _ in 0..probes {
        let local = [
            rng.signed() * half_x,
            rng.signed() * half_y,
            rng.signed() * half_z,
        ];
        let mut pos = mid;
        pos = add(pos, scale(axes[0], local[0]));
        pos = add(pos, scale(axes[1], local[1]));
        pos = add(pos, scale(axes[2], local[2]));
        let d = (marcher.de_at_point(pos, false) * calc.step_width).abs();
        if d.is_finite() {
            distances.push(d);
        }
    }
    crate::calc::statistics_off(false);
    distances.sort_unstable_by(f64::total_cmp);
    let picked = if distances.is_empty() {
        2.0 * half_y * 0.01
    } else {
        let i = (distances.len() * 15 / 1000).min(distances.len() - 1);
        distances[i] * 0.25
    };
    picked.clamp(2.0 * half_y * 1e-5, 2.0 * half_y * 0.1)
}

#[derive(Clone, Copy)]
struct Geometry {
    axes: [[f64; 3]; 3],
    mid: [f64; 3],
    camera: FlameCamera,
    half_x: f64,
    half_y: f64,
    half_z: f64,
    shell: f64,
}

struct WorkerResult {
    density: Vec<f32>,
    colour: Vec<[f32; 3]>,
    seeds: Vec<[f64; 3]>,
    accepted: usize,
}

fn sample_stage(
    scene: &Scene,
    opt: &DensityFlameParams,
    geom: &Geometry,
    samples: usize,
    threads: usize,
    around: Option<&[[f64; 3]]>,
) -> Result<WorkerResult, String> {
    let threads = threads.min((samples / 2_000).max(1));
    let parts: Vec<Result<WorkerResult, String>> = std::thread::scope(|scope| {
        (0..threads)
            .map(|worker| {
                let scene = scene.clone();
                let opt = opt.clone();
                let geom = *geom;
                let count = samples / threads + usize::from(worker < samples % threads);
                scope.spawn(move || sample_worker(&scene, &opt, geom, count, worker, around))
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|h| {
                h.join()
                    .unwrap_or_else(|_| Err("a density-flame worker panicked".into()))
            })
            .collect()
    });
    let mut parts = parts.into_iter();
    let mut all = parts.next().ok_or("no density-flame workers")??;
    for part in parts {
        merge(&mut all, part?);
    }
    Ok(all)
}

fn sample_worker(
    scene: &Scene,
    opt: &DensityFlameParams,
    geom: Geometry,
    samples: usize,
    worker: usize,
    around: Option<&[[f64; 3]]>,
) -> Result<WorkerResult, String> {
    let calc = CalcParams::new(scene)?;
    let mut marcher = Marcher::new(&calc, (opt.seed as usize ^ worker) as i32);
    crate::calc::statistics_off(true);
    let pixels = opt.width * opt.height;
    let mut out = WorkerResult {
        density: vec![0.0; pixels],
        colour: vec![[0.0; 3]; pixels],
        seeds: Vec::new(),
        accepted: 0,
    };
    let mut rng = SplitMix64(opt.seed ^ (worker as u64 + 1).wrapping_mul(0xD1B54A32D192ED03));
    for _ in 0..samples {
        let local = match around {
            Some(seeds) => {
                let base = seeds[(rng.next() as usize) % seeds.len()];
                let spread = geom.shell * 10.0;
                [
                    (base[0] + rng.signed() * spread).clamp(-geom.half_x, geom.half_x),
                    (base[1] + rng.signed() * spread).clamp(-geom.half_y, geom.half_y),
                    (base[2] + rng.signed() * spread).clamp(-geom.half_z, geom.half_z),
                ]
            }
            None => [
                rng.signed() * geom.half_x,
                rng.signed() * geom.half_y,
                rng.signed() * geom.half_z,
            ],
        };
        let mut pos = geom.mid;
        pos = add(pos, scale(geom.axes[0], local[0]));
        pos = add(pos, scale(geom.axes[1], local[1]));
        pos = add(pos, scale(geom.axes[2], local[2]));
        let q = (marcher.de_at_point(pos, false) * calc.step_width).abs() / geom.shell;
        if around.is_none() && q.is_finite() && q < 8.0 && out.seeds.len() < 100_000 {
            out.seeds.push(local);
        }
        if !q.is_finite() || q >= 3.5 {
            continue;
        }
        let weight = (-0.5 * q * q).exp() as f32;
        if weight <= 0.002 {
            continue;
        }
        let Some((x, y)) = geom.camera.project(pos, geom.half_x, geom.half_y) else {
            continue;
        };
        if x < 0.0 || x >= opt.width as f64 || y < 0.0 || y >= opt.height as f64 {
            continue;
        }
        let angle = (local[1].atan2(local[0]) / std::f64::consts::TAU) as f32;
        let phase =
            (angle + 0.5 + opt.color_shift + opt.depth_color * (local[2] / geom.half_z) as f32)
                .rem_euclid(1.0);
        let col = palette(scene, phase);
        splat_filtered(
            &mut out.density,
            &mut out.colour,
            opt.width,
            opt.height,
            x,
            y,
            weight,
            col,
            opt.filter,
        );
        out.accepted += 1;
    }
    crate::calc::statistics_off(false);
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
    to.seeds.extend(from.seeds);
    to.accepted += from.accepted;
}

struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }

    fn signed(&mut self) -> f64 {
        let unit = (self.next() >> 11) as f64 * (1.0 / ((1u64 << 53) as f64));
        unit * 2.0 - 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_surface_formula_is_not_misrepresented_as_difs_density() {
        let scene = Scene::preset("Integer Power").unwrap();
        let p = DensityFlameParams {
            width: 8,
            height: 8,
            samples: 1,
            ..Default::default()
        };
        let e = render(&scene, &p, &|_, _| {}).unwrap_err();
        assert!(e.contains("needs a dIFS shape"), "{e}");
    }
}
