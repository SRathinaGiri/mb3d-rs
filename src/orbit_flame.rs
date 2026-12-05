//! MB3D-native orbit-density rendering.
//!
//! Unlike the surface renderer this samples starting points, follows the
//! vectors visited by the scene's formula hybrid and draws those vectors as
//! luminous density.  It is intentionally not a JWildFire `.flame` renderer:
//! the scene, formula implementation, hybrid order, camera and palette are all
//! MB3D's.

use crate::calc::CalcParams;
use crate::math::{add, dot, normalise_matrix_to, scale};
use crate::scene::{CameraOptic, Scene};

#[derive(Clone, Debug)]
pub struct OrbitFlameParams {
    pub width: usize,
    pub height: usize,
    pub samples: usize,
    pub iterations: Option<i32>,
    /// Initial orbit vectors to omit (they still resemble the sampled box).
    pub burn: i32,
    pub seed: u64,
    /// Seed-volume depth relative to the view height (0 = camera plane).
    pub depth: f64,
    /// Density curve strength. Larger values bring up faint paths.
    pub exposure: f32,
    /// Strength of the blurred emitted-light layer (1 = normal, 0 = none).
    pub glow: f32,
    /// Palette rotation in turns.
    pub color_shift: f32,
    /// Palette movement with orbit depth.
    pub depth_color: f32,
    pub saturation: f32,
    /// Relative contribution of samples which did not escape.
    pub core: f32,
    /// Gaussian reconstruction radius in pixels.
    pub filter: f32,
    /// CPU workers, 0 = all available cores.
    pub threads: usize,
}

impl Default for OrbitFlameParams {
    fn default() -> Self {
        Self {
            width: 960,
            height: 540,
            samples: 750_000,
            iterations: None,
            seed: 1,
            depth: 0.0,
            burn: 4,
            exposure: 3.0,
            glow: 1.0,
            color_shift: 0.0,
            depth_color: 0.08,
            saturation: 1.0,
            core: 0.02,
            filter: 0.8,
            threads: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct OrbitFlameImage {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
    pub plotted: u64,
    pub escaped: usize,
    pub bounded: usize,
}

/// Render the paths visited by the scene's own formulas.
pub fn render(
    scene: &Scene,
    opt: &OrbitFlameParams,
    progress: &impl Fn(usize, usize),
) -> Result<OrbitFlameImage, String> {
    if opt.width < 2 || opt.height < 2 {
        return Err("orbit flame size must be at least 2x2".into());
    }
    if opt.samples == 0 {
        return Err("orbit flame needs at least one sample".into());
    }
    let calc = CalcParams::new(scene)?;
    let max_it = opt.iterations.unwrap_or(calc.max_it).clamp(1, 10_000);

    let pixels = opt
        .width
        .checked_mul(opt.height)
        .ok_or("orbit flame image is too large")?;
    // Several floating-point accumulation and glow buffers are live during
    // tone mapping. Refuse an allocation which would otherwise terminate the
    // process instead of returning a useful command-line error.
    if pixels > 40_000_000 {
        return Err("orbit flame image is too large (use at most 40 million pixels)".into());
    }
    let axes = normalise_matrix_to(1.0, &scene.vgrads);
    let aspect = opt.width as f64 / opt.height as f64;
    let half_y = 1.1 / scene.zoom.max(1e-30);
    let half_x = half_y * aspect;
    let half_z = half_y;
    let geom = OrbitGeometry {
        axes,
        sample_mid: scene.mid,
        camera: FlameCamera::new(scene, opt.width, opt.height, axes),
        half_x,
        half_y,
        half_z,
    };
    let threads = if opt.threads == 0 {
        std::thread::available_parallelism().map_or(4, |n| n.get())
    } else {
        opt.threads
    }
    .clamp(1, 32)
    .min((80_000_000 / pixels).max(1))
    .min((opt.samples / 2_000).max(1));
    let parts: Vec<Result<OrbitWorker, String>> = std::thread::scope(|scope| {
        (0..threads)
            .map(|worker| {
                let scene = scene.clone();
                let opt = opt.clone();
                let count = opt.samples / threads + usize::from(worker < opt.samples % threads);
                scope.spawn(move || orbit_worker(&scene, &opt, geom, count, worker, max_it))
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|h| {
                h.join()
                    .unwrap_or_else(|_| Err("an orbit-flame worker panicked".into()))
            })
            .collect()
    });
    let mut parts = parts.into_iter();
    let mut result = parts.next().ok_or("no orbit-flame workers")??;
    for part in parts {
        merge_orbit(&mut result, part?);
    }
    progress(opt.samples, opt.samples);
    let OrbitWorker {
        density,
        colour,
        plotted,
        escaped,
        bounded,
    } = result;

    let max_density = density.iter().copied().fold(0.0f32, f32::max);
    if max_density <= 0.0 {
        return Err("no orbit paths crossed this view; zoom out or increase --samples".into());
    }
    let exposure = opt.exposure.max(0.001);
    let scale_log = (1.0 + max_density * exposure).ln().recip();
    let mut linear = vec![[0.0f32; 3]; pixels];
    for i in 0..pixels {
        let d = density[i];
        if d > 0.0 {
            let light = ((1.0 + d * exposure).ln() * scale_log).powf(0.72);
            let luma = (colour[i][0] * 0.2126 + colour[i][1] * 0.7152 + colour[i][2] * 0.0722) / d;
            for k in 0..3 {
                let average = colour[i][k] / d;
                linear[i][k] = (luma + (average - luma) * opt.saturation.clamp(0.0, 3.0)) * light;
            }
        }
    }
    // A small separable glow makes low-density paths read like emitted light,
    // while the unblurred image keeps the orbit detail.
    let glow = blur(&linear, opt.width, opt.height);
    let mut rgb = vec![0u8; pixels * 3];
    for i in 0..pixels {
        for k in 0..3 {
            let v = (linear[i][k] + glow[i][k] * 0.28 * opt.glow.clamp(0.0, 5.0)).clamp(0.0, 1.0);
            rgb[i * 3 + k] = (v.powf(1.0 / 2.2) * 255.0 + 0.5) as u8;
        }
    }
    Ok(OrbitFlameImage {
        width: opt.width,
        height: opt.height,
        rgb,
        plotted,
        escaped,
        bounded,
    })
}

#[derive(Clone, Copy)]
struct OrbitGeometry {
    axes: [[f64; 3]; 3],
    sample_mid: [f64; 3],
    camera: FlameCamera,
    half_x: f64,
    half_y: f64,
    half_z: f64,
}

/// The flame renderers sample points in world space, then look at that same
/// cloud through each stereo eye.  MB3D's solid renderer starts rays on the
/// Z-start plane and lets them spread with depth; this is the inverse of that
/// (pinhole) projection.  Keeping the start-plane pixel size makes the flame
/// view and its stereo convergence follow the scene rather than inventing an
/// unrelated eye separation.
#[derive(Clone, Copy)]
pub(crate) struct FlameCamera {
    axes: [[f64; 3]; 3],
    mid: [f64; 3],
    xoff: f64,
    width: usize,
    height: usize,
    start_z: f64,
    pixel_step: f64,
    slope: f64,
    perspective: bool,
}

impl FlameCamera {
    pub(crate) fn new(scene: &Scene, width: usize, height: usize, axes: [[f64; 3]; 3]) -> Self {
        let fov = scene.fov_y.to_radians().clamp(0.02, 3.0);
        Self {
            axes,
            mid: scene.stereo_mid(),
            xoff: scene.stereo_xoff() as f64,
            width,
            height,
            start_z: scene.z_start - scene.mid[2],
            // Preserve the scene's vertical field when a flame preview uses
            // a different pixel size from the main image.
            pixel_step: scene.step_width() * scene.height as f64 / height as f64,
            slope: 2.0 * (0.5 * fov).tan() / height as f64,
            perspective: matches!(scene.optic, CameraOptic::Common | CameraOptic::Planar),
        }
    }

    pub(crate) fn project(&self, point: [f64; 3], half_x: f64, half_y: f64) -> Option<(f64, f64)> {
        let p = [
            point[0] - self.mid[0],
            point[1] - self.mid[1],
            point[2] - self.mid[2],
        ];
        let x = dot(&p, &self.axes[0]);
        let y = dot(&p, &self.axes[1]);
        if !self.perspective {
            return Some((
                (self.xoff + x / (2.0 * half_x)) * (self.width - 1) as f64,
                (0.5 + y / (2.0 * half_y)) * (self.height - 1) as f64,
            ));
        }

        let z = dot(&p, &self.axes[2]);
        let dz = z - self.start_z;
        let den = self.pixel_step + dz * self.slope;
        // The virtual eye is where den becomes zero. Points there or behind
        // it do not have a forward image projection.
        if !den.is_finite() || den <= 1e-15 {
            return None;
        }
        let w = self.width as f64;
        let px = (x + 0.5 * w * self.pixel_step - dz * self.slope * (1.0 - self.xoff * w)) / den;
        let py = 0.5 * self.height as f64 + y / den;
        Some((px, py))
    }

    /// Distance along the view axis. Smaller values are nearer the eye.
    pub(crate) fn depth(&self, point: [f64; 3]) -> f32 {
        let p = [
            point[0] - self.mid[0],
            point[1] - self.mid[1],
            point[2] - self.mid[2],
        ];
        dot(&p, &self.axes[2]) as f32
    }
}

struct OrbitWorker {
    density: Vec<f32>,
    colour: Vec<[f32; 3]>,
    plotted: u64,
    escaped: usize,
    bounded: usize,
}

fn orbit_worker(
    scene: &Scene,
    opt: &OrbitFlameParams,
    geom: OrbitGeometry,
    samples: usize,
    worker: usize,
    max_it: i32,
) -> Result<OrbitWorker, String> {
    let calc = CalcParams::new(scene)?;
    let mut it = calc.new_iteration();
    it.max_it = max_it;
    let mut rng = SplitMix64(opt.seed ^ (worker as u64 + 1).wrapping_mul(0xD1B54A32D192ED03));
    let mut orbit: Vec<([f64; 4], i32)> = Vec::with_capacity(max_it as usize);
    let mut out = OrbitWorker {
        density: vec![0.0; opt.width * opt.height],
        colour: vec![[0.0; 3]; opt.width * opt.height],
        plotted: 0,
        escaped: 0,
        bounded: 0,
    };
    for _ in 0..samples {
        let local = [
            rng.signed() * geom.half_x,
            rng.signed() * geom.half_y,
            rng.signed() * geom.half_z * opt.depth.clamp(0.0, 4.0),
        ];
        let mut c = geom.sample_mid;
        c = add(c, scale(geom.axes[0], local[0]));
        c = add(c, scale(geom.axes[1], local[1]));
        c = add(c, scale(geom.axes[2], local[2]));
        it.c = c;
        orbit.clear();
        it.orbit(calc.mode, &calc.slots, |v, n| {
            if n > opt.burn && v.iter().all(|x| x.is_finite()) {
                orbit.push((v, n));
            }
        });
        let weight = if it.rout > it.rstop {
            out.escaped += 1;
            1.0
        } else {
            out.bounded += 1;
            opt.core.max(0.0)
        };
        if weight <= 0.0 {
            continue;
        }
        for &(v, n) in &orbit {
            let Some((x, y)) = geom
                .camera
                .project([v[0], v[1], v[2]], geom.half_x, geom.half_y)
            else {
                continue;
            };
            if x < 0.0 || x >= opt.width as f64 || y < 0.0 || y >= opt.height as f64 {
                continue;
            }
            let p = [
                v[0] - geom.sample_mid[0],
                v[1] - geom.sample_mid[1],
                v[2] - geom.sample_mid[2],
            ];
            let phase = ((n - 1) as f32 / (max_it - 1).max(1) as f32
                + opt.color_shift
                + opt.depth_color * (dot(&p, &geom.axes[2]) / geom.half_z) as f32)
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
            out.plotted += 1;
        }
    }
    Ok(out)
}

fn merge_orbit(to: &mut OrbitWorker, from: OrbitWorker) {
    for (a, b) in to.density.iter_mut().zip(from.density) {
        *a += b;
    }
    for (a, b) in to.colour.iter_mut().zip(from.colour) {
        for k in 0..3 {
            a[k] += b[k];
        }
    }
    to.plotted += from.plotted;
    to.escaped += from.escaped;
    to.bounded += from.bounded;
}

pub(crate) fn palette(scene: &Scene, t: f32) -> [f32; 3] {
    let p = &scene.lighting.palette;
    let x = (t.clamp(0.0, 1.0) * 32767.0) as u16;
    let hi = p
        .iter()
        .position(|c| c.position >= x)
        .unwrap_or(p.len() - 1);
    let lo = hi.saturating_sub(1);
    let a = p[lo];
    let b = p[hi];
    let f = if hi == lo {
        0.0
    } else {
        (x.saturating_sub(a.position)) as f32
            / (b.position.saturating_sub(a.position)).max(1) as f32
    };
    let mut out = [0.0; 3];
    for k in 0..3 {
        out[k] = (a.diffuse[k] as f32 + f * (b.diffuse[k] as f32 - a.diffuse[k] as f32)) / 255.0;
    }
    out
}

pub(crate) fn splat(
    density: &mut [f32],
    colour: &mut [[f32; 3]],
    width: usize,
    height: usize,
    x: f64,
    y: f64,
    weight: f32,
    col: [f32; 3],
) {
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (fx, fy) = ((x - x0 as f64) as f32, (y - y0 as f64) as f32);
    for (xx, wx) in [(x0, 1.0 - fx), ((x0 + 1).min(width - 1), fx)] {
        for (yy, wy) in [(y0, 1.0 - fy), ((y0 + 1).min(height - 1), fy)] {
            let w = weight * wx * wy;
            let i = yy.min(height - 1) * width + xx.min(width - 1);
            density[i] += w;
            for k in 0..3 {
                colour[i][k] += col[k] * w;
            }
        }
    }
}

/// A Gaussian reconstruction filter around a projected sample. `radius` is
/// its standard deviation in pixels; small radii use the faster bilinear
/// filter above.
pub(crate) fn splat_filtered(
    density: &mut [f32],
    colour: &mut [[f32; 3]],
    width: usize,
    height: usize,
    x: f64,
    y: f64,
    weight: f32,
    col: [f32; 3],
    radius: f32,
) {
    if radius <= 0.65 {
        return splat(density, colour, width, height, x, y, weight, col);
    }
    let radius = radius.clamp(0.65, 4.0) as f64;
    let reach = (radius * 2.5).ceil() as isize;
    let (cx, cy) = (x.floor() as isize, y.floor() as isize);
    let inv = -0.5 / (radius * radius);
    for yy in (cy - reach).max(0)..=(cy + reach).min(height as isize - 1) {
        for xx in (cx - reach).max(0)..=(cx + reach).min(width as isize - 1) {
            let (dx, dy) = (xx as f64 + 0.5 - x, yy as f64 + 0.5 - y);
            let w = weight * ((dx * dx + dy * dy) * inv).exp() as f32;
            if w < weight * 0.002 {
                continue;
            }
            let i = yy as usize * width + xx as usize;
            density[i] += w;
            for k in 0..3 {
                colour[i][k] += col[k] * w;
            }
        }
    }
}

pub(crate) fn blur(src: &[[f32; 3]], width: usize, height: usize) -> Vec<[f32; 3]> {
    let stride = glow_stride(height);
    if stride == 1 {
        return blur_unit(src, width, height);
    }

    // Blur a downsampled light buffer, then interpolate it back. This gives
    // large renders a continuous, inexpensive bloom instead of sampling a
    // wide kernel at isolated offsets (which would make ghost dots).
    let low_w = width.div_ceil(stride);
    let low_h = height.div_ceil(stride);
    let mut low = vec![[0.0f32; 3]; low_w * low_h];
    for ly in 0..low_h {
        for lx in 0..low_w {
            let x1 = ((lx + 1) * stride).min(width);
            let y1 = ((ly + 1) * stride).min(height);
            let mut n = 0.0f32;
            for y in ly * stride..y1 {
                for x in lx * stride..x1 {
                    for k in 0..3 {
                        low[ly * low_w + lx][k] += src[y * width + x][k];
                    }
                    n += 1.0;
                }
            }
            for k in 0..3 {
                low[ly * low_w + lx][k] /= n.max(1.0);
            }
        }
    }
    let low = blur_unit(&low, low_w, low_h);
    let mut out = vec![[0.0f32; 3]; src.len()];
    for y in 0..height {
        let fy = (y as f32 + 0.5) / stride as f32 - 0.5;
        let y0f = fy.floor() as isize;
        let y0 = y0f.clamp(0, low_h as isize - 1) as usize;
        let y1 = (y0f + 1).clamp(0, low_h as isize - 1) as usize;
        let wy = fy - y0f as f32;
        for x in 0..width {
            let fx = (x as f32 + 0.5) / stride as f32 - 0.5;
            let x0f = fx.floor() as isize;
            let x0 = x0f.clamp(0, low_w as isize - 1) as usize;
            let x1 = (x0f + 1).clamp(0, low_w as isize - 1) as usize;
            let wx = fx - x0f as f32;
            for k in 0..3 {
                let a = low[y0 * low_w + x0][k] * (1.0 - wx) + low[y0 * low_w + x1][k] * wx;
                let b = low[y1 * low_w + x0][k] * (1.0 - wx) + low[y1 * low_w + x1][k] * wx;
                out[y * width + x][k] = a * (1.0 - wy) + b * wy;
            }
        }
    }
    out
}

fn blur_unit(src: &[[f32; 3]], width: usize, height: usize) -> Vec<[f32; 3]> {
    let weights = [1.0f32, 4.0, 6.0, 4.0, 1.0];
    let mut tmp = vec![[0.0; 3]; src.len()];
    let mut out = vec![[0.0; 3]; src.len()];
    for y in 0..height {
        for x in 0..width {
            for (j, w) in weights.iter().enumerate() {
                let xx = (x as isize + j as isize - 2).clamp(0, width as isize - 1) as usize;
                for k in 0..3 {
                    tmp[y * width + x][k] += src[y * width + xx][k] * *w / 16.0;
                }
            }
        }
    }
    for y in 0..height {
        for x in 0..width {
            for (j, w) in weights.iter().enumerate() {
                let yy = (y as isize + j as isize - 2).clamp(0, height as isize - 1) as usize;
                for k in 0..3 {
                    out[y * width + x][k] += tmp[yy * width + x][k] * *w / 16.0;
                }
            }
        }
    }
    out
}

fn glow_stride(height: usize) -> usize {
    ((height as f32 / 360.0).round() as usize).clamp(1, 8)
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
    fn tiny_render_is_deterministic_and_non_black() {
        let scene = Scene::preset("Integer Power").unwrap();
        let p = OrbitFlameParams {
            width: 48,
            height: 32,
            samples: 2_000,
            iterations: Some(12),
            ..Default::default()
        };
        let a = render(&scene, &p, &|_, _| {}).unwrap();
        let b = render(&scene, &p, &|_, _| {}).unwrap();
        assert_eq!(a.rgb, b.rgb);
        assert!(a.rgb.iter().any(|&v| v != 0));
        assert!(a.plotted > 0);
    }

    #[test]
    fn stereo_eyes_use_different_off_axis_views() {
        let mut scene = Scene::preset("Integer Power").unwrap();
        scene.stereo_screen = [1.0, 2.0, 1.5];
        let p = OrbitFlameParams {
            width: 48,
            height: 32,
            samples: 2_000,
            iterations: Some(12),
            ..Default::default()
        };
        scene.stereo_mode = 4;
        let left = render(&scene, &p, &|_, _| {}).unwrap();
        scene.stereo_mode = 3;
        let right = render(&scene, &p, &|_, _| {}).unwrap();
        assert_ne!(left.rgb, right.rgb);
    }

    #[test]
    fn stereo_parallax_changes_with_depth() {
        let mut scene = Scene::preset("Integer Power").unwrap();
        scene.stereo_screen = [1.0, 2.0, 1.5];
        let axes = normalise_matrix_to(1.0, &scene.vgrads);
        let point = |z: f64| add(scene.mid, scale(axes[2], z));

        scene.stereo_mode = 4;
        let left = FlameCamera::new(&scene, 480, 270, axes);
        scene.stereo_mode = 3;
        let right = FlameCamera::new(&scene, 480, 270, axes);
        let half_y = 1.1 / scene.zoom;
        let half_x = half_y * 480.0 / 270.0;
        let disparity = |z| {
            let lx = left.project(point(z), half_x, half_y).unwrap().0;
            let rx = right.project(point(z), half_x, half_y).unwrap().0;
            lx - rx
        };

        let near = disparity(-0.25 * half_y);
        let far = disparity(0.75 * half_y);
        assert!((near - far).abs() > 0.1, "near {near}, far {far}");
    }

    #[test]
    fn flame_projection_inverts_the_solid_planar_camera() {
        let mut scene = Scene::preset("Integer Power").unwrap();
        scene.optic = CameraOptic::Planar;
        scene.width = 480;
        scene.height = 270;
        let axes = normalise_matrix_to(1.0, &scene.vgrads);
        let camera = FlameCamera::new(&scene, scene.width as usize, scene.height as usize, axes);
        let calc = CalcParams::new(&scene).unwrap();
        let marcher = crate::calc::Marcher::new(&calc, 1);
        let (start, direction) = marcher.ray(123.0, 87.0);
        let point = add(start, scale(direction, 100.0));
        let (x, y) = camera.project(point, 1.0, 1.0).unwrap();
        assert!((x - 123.0).abs() < 1e-6, "projected x {x}");
        assert!((y - 87.0).abs() < 1e-6, "projected y {y}");
    }

    #[test]
    fn glow_radius_follows_output_resolution() {
        assert_eq!(glow_stride(360), 1);
        assert_eq!(glow_stride(1080), 3);
        assert_eq!(glow_stride(2700), 8);

        let constant = vec![[0.25, 0.5, 0.75]; 16 * 720];
        let blurred = blur(&constant, 16, 720);
        for (a, b) in blurred.iter().zip(constant) {
            for k in 0..3 {
                assert!((a[k] - b[k]).abs() < 1e-5);
            }
        }
    }
}
