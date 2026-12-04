//! MB3D-native orbit-density rendering.
//!
//! Unlike the surface renderer this samples starting points, follows the
//! vectors visited by the scene's formula hybrid and draws those vectors as
//! luminous density.  It is intentionally not a JWildFire `.flame` renderer:
//! the scene, formula implementation, hybrid order, camera and palette are all
//! MB3D's.

use crate::calc::CalcParams;
use crate::math::{add, dot, normalise_matrix_to, scale};
use crate::scene::Scene;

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
    /// Relative contribution of samples which did not escape.
    pub core: f32,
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
            core: 0.02,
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
    let mut it = calc.new_iteration();
    it.max_it = opt.iterations.unwrap_or(calc.max_it).clamp(1, 10_000);
    let max_it = it.max_it.max(1);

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
    let mut density = vec![0.0f32; pixels];
    let mut colour = vec![[0.0f32; 3]; pixels];
    let axes = normalise_matrix_to(1.0, &scene.vgrads);
    let aspect = opt.width as f64 / opt.height as f64;
    let half_y = 1.1 / scene.zoom.max(1e-30);
    let half_x = half_y * aspect;
    let half_z = half_y;
    let mut rng = SplitMix64(opt.seed);
    let mut orbit: Vec<([f64; 4], i32)> = Vec::with_capacity(max_it as usize);
    let (mut escaped, mut bounded, mut plotted) = (0usize, 0usize, 0u64);
    let tick = (opt.samples / 100).max(1);

    for sample in 0..opt.samples {
        let local = [
            rng.signed() * half_x,
            rng.signed() * half_y,
            rng.signed() * half_z * opt.depth.clamp(0.0, 4.0),
        ];
        let mut c = scene.mid;
        c = add(c, scale(axes[0], local[0]));
        c = add(c, scale(axes[1], local[1]));
        c = add(c, scale(axes[2], local[2]));
        it.c = c;
        orbit.clear();
        it.orbit(calc.mode, &calc.slots, |v, n| {
            // The first vector mostly redraws the uniformly sampled volume;
            // later vectors reveal the formula's structure.
            if n > opt.burn && v.iter().all(|x| x.is_finite()) {
                orbit.push((v, n));
            }
        });
        // Infinity is an ordinary escaped orbit; only NaN follows Rust's
        // false comparison and remains in the bounded/faulted group.
        let did_escape = it.rout > it.rstop;
        let sample_weight = if did_escape {
            escaped += 1;
            1.0
        } else {
            bounded += 1;
            opt.core.max(0.0)
        };
        if sample_weight > 0.0 {
            for &(v, n) in &orbit {
                let p = [
                    v[0] - scene.mid[0],
                    v[1] - scene.mid[1],
                    v[2] - scene.mid[2],
                ];
                let px = 0.5 + dot(&p, &axes[0]) / (2.0 * half_x);
                let py = 0.5 + dot(&p, &axes[1]) / (2.0 * half_y);
                if !(0.0..1.0).contains(&px) || !(0.0..1.0).contains(&py) {
                    continue;
                }
                let x = px * (opt.width - 1) as f64;
                let y = py * (opt.height - 1) as f64;
                let phase = ((n - 1) as f32 / (max_it - 1).max(1) as f32
                    + 0.08 * (dot(&p, &axes[2]) / half_z) as f32)
                    .rem_euclid(1.0);
                let col = palette(scene, phase);
                splat(
                    &mut density,
                    &mut colour,
                    opt.width,
                    opt.height,
                    x,
                    y,
                    sample_weight,
                    col,
                );
                plotted += 1;
            }
        }
        if sample % tick == 0 || sample + 1 == opt.samples {
            progress(sample + 1, opt.samples);
        }
    }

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
            for k in 0..3 {
                let average = colour[i][k] / d;
                linear[i][k] = average * light;
            }
        }
    }
    // A small separable glow makes low-density paths read like emitted light,
    // while the unblurred image keeps the orbit detail.
    let glow = blur(&linear, opt.width, opt.height);
    let mut rgb = vec![0u8; pixels * 3];
    for i in 0..pixels {
        for k in 0..3 {
            let v = (linear[i][k] + glow[i][k] * 0.28).clamp(0.0, 1.0);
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

pub(crate) fn blur(src: &[[f32; 3]], width: usize, height: usize) -> Vec<[f32; 3]> {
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
}
