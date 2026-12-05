//! Luminous density rendering around dIFS distance-field surfaces.

use crate::calc::{CalcParams, Marcher};
use crate::math::{add, normalise_matrix_to, scale};
use crate::orbit_flame::{blur, splat_filtered, FlameCamera};
use crate::scene::Scene;

/// How samples behind the nearest luminous shell contribute to a pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DepthOcclusion {
    /// Add every shell crossing, the original fully translucent flame look.
    Transparent,
    /// Retain a glow from behind while making the nearer surface readable.
    Soft,
    /// Keep only a narrow layer around the nearest surface.
    Opaque,
}

impl DepthOcclusion {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "transparent" | "off" | "none" => Some(Self::Transparent),
            "soft" => Some(Self::Soft),
            "opaque" | "hard" => Some(Self::Opaque),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Transparent => "transparent",
            Self::Soft => "soft depth",
            Self::Opaque => "opaque depth",
        }
    }
}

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
    /// Strength of the blurred emitted-light layer (1 = normal, 0 = none).
    pub glow: f32,
    /// Palette rotation in turns.
    pub color_shift: f32,
    /// Palette movement from the back to the front of the sampled volume.
    pub depth_color: f32,
    pub saturation: f32,
    /// Gaussian reconstruction radius in pixels.
    pub filter: f32,
    /// Attenuation of shell samples hidden behind a nearer surface.
    pub occlusion: DepthOcclusion,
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
            glow: 1.0,
            color_shift: 0.0,
            depth_color: 0.16,
            saturation: 1.0,
            filter: 1.15,
            occlusion: DepthOcclusion::Soft,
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
    // Use the same pixel grid for projection and for the exact surface-depth
    // prepass. This preserves the scene's vertical field of view even when
    // the flame image has a different resolution.
    let mut camera_scene = scene.clone();
    let vertical_span = scene.step_width() * scene.height.max(1) as f64;
    camera_scene.width = opt.width as i32;
    camera_scene.height = opt.height as i32;
    camera_scene.zoom = 2.1345 * opt.height as f64 / (vertical_span.max(1e-300) * opt.width as f64);
    let geom = Geometry {
        axes,
        mid,
        camera: FlameCamera::new(&camera_scene, opt.width, opt.height, axes),
        half_x,
        half_y,
        half_z,
        shell,
    };
    let depth_falloff = match opt.occlusion {
        DepthOcclusion::Transparent => None,
        // Soft depth keeps a visible contribution from the rear surface but
        // prevents it from replacing the colour of the front surface.
        DepthOcclusion::Soft => Some((half_z * 0.02).max(shell * 8.0) as f32),
        // Opaque depth retains enough range for a smooth shell rather than a
        // noisy single nearest sample.
        DepthOcclusion::Opaque => Some((shell * 2.0).max(half_z * 0.002) as f32),
    };
    // Soft depth should establish which surface is in front without turning
    // the flame into an opaque solid. A small part of every rear sample is
    // transmitted; the remainder still follows the depth falloff. Opaque
    // deliberately has no transmitted component.
    let rear_transmission = match opt.occlusion {
        DepthOcclusion::Soft => 0.24,
        _ => 0.0,
    };
    let threads = if opt.threads == 0 {
        std::thread::available_parallelism().map_or(4, |n| n.get())
    } else {
        opt.threads
    }
    .clamp(1, 32)
    .min((80_000_000 / pixels).max(1));
    let front_surface = if depth_falloff.is_some() {
        Some(surface_map(&camera_scene, &geom, threads)?)
    } else {
        None
    };
    let adaptive = opt.adaptive && opt.samples >= 20_000;
    let search = if adaptive {
        (opt.samples / 4).max(10_000).min(opt.samples)
    } else {
        opt.samples
    };
    let mut result = sample_stage(
        scene,
        opt,
        &geom,
        search,
        threads,
        None,
        front_surface.as_deref(),
        depth_falloff,
        rear_transmission,
    )?;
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
            front_surface.as_deref(),
            depth_falloff,
            rear_transmission,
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
            let v = (linear[i][k] + glow[i][k] * 0.5 * opt.glow.clamp(0.0, 5.0)).clamp(0.0, 1.0);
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

/// Exact first visible dIFS surface for every output pixel, using the same
/// marcher as the solid renderer. Unlike a minimum taken from random shell
/// samples, this has stable silhouettes and cannot be moved forward by a
/// faint Gaussian or reconstruction-filter tail.
#[derive(Clone, Copy)]
struct SurfacePixel {
    depth: f32,
    local: [f32; 3],
}

impl SurfacePixel {
    const BACKGROUND: Self = Self {
        depth: f32::INFINITY,
        local: [0.0; 3],
    };
}

fn surface_map(
    scene: &Scene,
    geom: &Geometry,
    threads: usize,
) -> Result<Vec<SurfacePixel>, String> {
    let calc = CalcParams::new(scene)?;
    let width = scene.width.max(1) as usize;
    let height = scene.height.max(1) as usize;
    let threads = threads.clamp(1, height);
    let rows = height.div_ceil(threads);
    let parts: Vec<(usize, Vec<SurfacePixel>)> = std::thread::scope(|scope| {
        (0..threads)
            .filter_map(|worker| {
                let y0 = worker * rows;
                let y1 = (y0 + rows).min(height);
                (y0 < y1).then(|| {
                    let calc = &calc;
                    let geom = *geom;
                    scope.spawn(move || {
                        crate::calc::statistics_off(true);
                        let mut marcher = Marcher::new(calc, 0);
                        let mut out = Vec::with_capacity((y1 - y0) * width);
                        for y in y0..y1 {
                            for x in 0..width {
                                marcher.seed = crate::calc::pixel_seed(y as i64, x as i64);
                                let hit = marcher.march_pixel(x as i32, y as i32);
                                out.push(if hit.is_background() {
                                    SurfacePixel::BACKGROUND
                                } else {
                                    let point = marcher.it.c;
                                    let p = [
                                        point[0] - geom.mid[0],
                                        point[1] - geom.mid[1],
                                        point[2] - geom.mid[2],
                                    ];
                                    SurfacePixel {
                                        depth: geom.camera.depth(point),
                                        local: [
                                            crate::math::dot(&p, &geom.axes[0]) as f32,
                                            crate::math::dot(&p, &geom.axes[1]) as f32,
                                            crate::math::dot(&p, &geom.axes[2]) as f32,
                                        ],
                                    }
                                });
                            }
                        }
                        crate::calc::statistics_off(false);
                        (y0, out)
                    })
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|h| h.join().expect("density-flame depth worker panicked"))
            .collect()
    });
    let mut depth = vec![SurfacePixel::BACKGROUND; width * height];
    for (y0, part) in parts {
        let i = y0 * width;
        depth[i..i + part.len()].copy_from_slice(&part);
    }
    Ok(depth)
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
    front_surface: Option<&[SurfacePixel]>,
    depth_falloff: Option<f32>,
    rear_transmission: f32,
) -> Result<WorkerResult, String> {
    let threads = threads.min((samples / 2_000).max(1));
    let parts: Vec<Result<WorkerResult, String>> = std::thread::scope(|scope| {
        (0..threads)
            .map(|worker| {
                let scene = scene.clone();
                let opt = opt.clone();
                let geom = *geom;
                let count = samples / threads + usize::from(worker < samples % threads);
                scope.spawn(move || {
                    sample_worker(
                        &scene,
                        &opt,
                        geom,
                        count,
                        worker,
                        around,
                        front_surface,
                        depth_falloff,
                        rear_transmission,
                    )
                })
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
    front_surface: Option<&[SurfacePixel]>,
    depth_falloff: Option<f32>,
    rear_transmission: f32,
) -> Result<WorkerResult, String> {
    let calc = CalcParams::new(scene)?;
    let lighting = crate::render::effective_lighting(scene);
    let paint_camera = crate::render::paint_camera(scene, &calc);
    let light_vals = crate::render::light_vals(scene, &lighting, &paint_camera);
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
                let candidate = [
                    base[0] + rng.signed() * spread,
                    base[1] + rng.signed() * spread,
                    base[2] + rng.signed() * spread,
                ];
                // Clamping concentrates probability on a box face and can
                // make a bright seam. Out-of-volume proposals are rejected.
                if front_surface.is_none()
                    && (candidate[0].abs() > geom.half_x
                        || candidate[1].abs() > geom.half_y
                        || candidate[2].abs() > geom.half_z)
                {
                    continue;
                }
                candidate
            }
            None => match (front_surface, depth_falloff) {
                (Some(front_surface), Some(falloff)) => {
                    // Draw from the actual per-eye perspective view. The old
                    // centre-aligned box could omit the visible front half of
                    // an object; the exact depth buffer would then hide all
                    // remaining (rear) samples and leave a black cut.
                    let px = (rng.signed() * 0.5 + 0.5) * (opt.width - 1) as f64;
                    let py = (rng.signed() * 0.5 + 0.5) * (opt.height - 1) as f64;
                    let ix = px.round().clamp(0.0, (opt.width - 1) as f64) as usize;
                    let iy = py.round().clamp(0.0, (opt.height - 1) as f64) as usize;
                    let front = front_surface[iy * opt.width + ix];
                    if !front.depth.is_finite() {
                        continue;
                    }
                    let near = -3.5 * geom.shell;
                    // Most samples stay near the exact first surface so its
                    // silhouette remains complete. In Soft mode, also send
                    // part of the search farther down the same camera ray so
                    // rear shells can contribute through the translucent
                    // depth blend. Opaque needs only the nearest layer.
                    let near_surface = rear_transmission <= 0.0 || rng.signed() < 0.35;
                    let far = if near_surface {
                        3.5 * geom.shell + 6.0 * falloff as f64
                    } else {
                        2.0 * geom.half_z
                    };
                    let mut local = front.local.map(|v| v as f64);
                    // A little lateral jitter gives the adaptive stage a
                    // three-dimensional patch rather than one line per ray.
                    local[0] += rng.signed() * 2.0 * geom.shell;
                    local[1] += rng.signed() * 2.0 * geom.shell;
                    local[2] += near + (rng.signed() * 0.5 + 0.5) * (far - near);
                    local
                }
                _ => [
                    rng.signed() * geom.half_x,
                    rng.signed() * geom.half_y,
                    rng.signed() * geom.half_z,
                ],
            },
        };
        let mut pos = geom.mid;
        pos = add(pos, scale(geom.axes[0], local[0]));
        pos = add(pos, scale(geom.axes[1], local[1]));
        pos = add(pos, scale(geom.axes[2], local[2]));
        let de = marcher.de_at_point(pos, true);
        let q = (de * calc.step_width).abs() / geom.shell;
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
        let (si_gradient, otrap) = marcher.color_values(de);
        let phase_shift = opt.color_shift + opt.depth_color * (local[2] / geom.half_z) as f32;
        let col = surface_colour(
            &light_vals,
            lighting.color_on_otrap,
            si_gradient,
            otrap,
            phase_shift,
        );
        if let (Some(front_surface), Some(falloff)) = (front_surface, depth_falloff) {
            splat_depth_filtered(
                &mut out.density,
                &mut out.colour,
                front_surface,
                opt.width,
                opt.height,
                x,
                y,
                geom.camera.depth(pos),
                falloff,
                rear_transmission,
                weight,
                col,
                opt.filter,
            );
        } else {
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
        }
        out.accepted += 1;
    }
    crate::calc::statistics_off(false);
    Ok(out)
}

/// The same formula colouring values and palette mapping as the solid
/// renderer. Palette/depth shift remain useful by rotating the formula's
/// colour coordinate rather than replacing it with screen-space angle.
fn surface_colour(
    lighting: &crate::lighting::LightVals,
    color_on_otrap: bool,
    mut si_gradient: u16,
    mut otrap: u16,
    shift: f32,
) -> [f32; 3] {
    let delta = (shift * 32768.0).round() as i32;
    let rotate = |v: u16| {
        let side = v & 0x8000;
        side | (((v & 0x7FFF) as i32 + delta).rem_euclid(32768) as u16)
    };
    if color_on_otrap {
        otrap = rotate(otrap);
    } else {
        si_gradient = rotate(si_gradient);
    }
    lighting.palette_color(si_gradient, otrap).0
}

fn merge(to: &mut WorkerResult, from: WorkerResult) {
    let WorkerResult {
        density,
        colour,
        seeds,
        accepted,
    } = from;
    for (a, b) in to.density.iter_mut().zip(density) {
        *a += b;
    }
    for (a, b) in to.colour.iter_mut().zip(colour) {
        for k in 0..3 {
            a[k] += b[k];
        }
    }
    to.seeds.extend(seeds);
    to.accepted += accepted;
}

#[allow(clippy::too_many_arguments)]
fn splat_depth_filtered(
    density: &mut [f32],
    colour: &mut [[f32; 3]],
    front_surface: &[SurfacePixel],
    width: usize,
    height: usize,
    x: f64,
    y: f64,
    sample_depth: f32,
    falloff: f32,
    rear_transmission: f32,
    weight: f32,
    col: [f32; 3],
    radius: f32,
) {
    let mut put = |xx: usize, yy: usize, w: f32| {
        if w <= 0.0 {
            return;
        }
        let i = yy * width + xx;
        let front = front_surface[i].depth;
        let behind = if front.is_finite() {
            (sample_depth - front).max(0.0)
        } else {
            0.0
        };
        let transmission = rear_transmission.clamp(0.0, 1.0);
        let depth_weight =
            transmission + (1.0 - transmission) * (-behind / falloff.max(1e-20)).exp();
        let add = w * depth_weight;
        density[i] += add;
        for k in 0..3 {
            colour[i][k] += col[k] * add;
        }
    };

    if radius <= 0.65 {
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (fx, fy) = ((x - x0 as f64) as f32, (y - y0 as f64) as f32);
        for (xx, wx) in [(x0, 1.0 - fx), ((x0 + 1).min(width - 1), fx)] {
            for (yy, wy) in [(y0, 1.0 - fy), ((y0 + 1).min(height - 1), fy)] {
                put(xx, yy, weight * wx * wy);
            }
        }
        return;
    }

    let radius = radius.clamp(0.65, 4.0) as f64;
    let reach = (radius * 2.5).ceil() as isize;
    let (cx, cy) = (x.floor() as isize, y.floor() as isize);
    let inv = -0.5 / (radius * radius);
    for yy in (cy - reach).max(0)..=(cy + reach).min(height as isize - 1) {
        for xx in (cx - reach).max(0)..=(cx + reach).min(width as isize - 1) {
            let (dx, dy) = (xx as f64 + 0.5 - x, yy as f64 + 0.5 - y);
            let w = weight * ((dx * dx + dy * dy) * inv).exp() as f32;
            if w >= weight * 0.002 {
                put(xx as usize, yy as usize, w);
            }
        }
    }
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

    fn two_depth_splats(
        falloff: f32,
        rear_transmission: f32,
        far_first: bool,
    ) -> (Vec<f32>, Vec<[f32; 3]>) {
        let mut density = vec![0.0; 9];
        let mut colour = vec![[0.0; 3]; 9];
        let front_surface = vec![
            SurfacePixel {
                depth: 0.0,
                local: [0.0; 3],
            };
            9
        ];
        let mut put = |z, col| {
            splat_depth_filtered(
                &mut density,
                &mut colour,
                &front_surface,
                3,
                3,
                1.0,
                1.0,
                z,
                falloff,
                rear_transmission,
                1.0,
                col,
                0.5,
            )
        };
        let near = (0.0, [1.0, 0.0, 0.0]);
        let far = (1.0, [0.0, 0.0, 1.0]);
        if far_first {
            put(far.0, far.1);
            put(near.0, near.1);
        } else {
            put(near.0, near.1);
            put(far.0, far.1);
        }
        (density, colour)
    }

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

    #[test]
    fn depth_compositing_is_independent_of_sample_order() {
        let (ad, ac) = two_depth_splats(0.5, 0.24, false);
        let (bd, bc) = two_depth_splats(0.5, 0.24, true);
        for (a, b) in ad.iter().zip(bd.iter()) {
            assert!((a - b).abs() < 1e-6, "density {a} != {b}");
        }
        for (a, b) in ac.iter().flatten().zip(bc.iter().flatten()) {
            assert!((a - b).abs() < 1e-6, "colour {a} != {b}");
        }
    }

    #[test]
    fn opaque_depth_hides_more_of_the_far_shell_than_soft_depth() {
        let (_, soft) = two_depth_splats(0.5, 0.24, false);
        let (_, opaque) = two_depth_splats(0.02, 0.0, false);
        assert!(soft[4][2] > opaque[4][2] + 0.01);
        assert!(soft[4][2] >= 0.24, "rear light should remain transmitted");
        assert_eq!(DepthOcclusion::parse("soft"), Some(DepthOcclusion::Soft));
    }

    #[test]
    fn formula_colour_uses_the_solid_palette_mapping() {
        let scene = Scene::preset("Integer Power").unwrap();
        let lighting = crate::render::effective_lighting(&scene);
        let calc = CalcParams::new(&scene).unwrap();
        let camera = crate::render::paint_camera(&scene, &calc);
        let light_vals = crate::render::light_vals(&scene, &lighting, &camera);
        let a = surface_colour(&light_vals, lighting.color_on_otrap, 2000, 8000, 0.0);
        assert_eq!(a, light_vals.palette_color(2000, 8000).0);
    }
}
