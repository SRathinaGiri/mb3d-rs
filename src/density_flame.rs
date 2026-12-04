//! Luminous density rendering around dIFS distance-field surfaces.

use crate::calc::{CalcParams, Marcher};
use crate::math::{add, normalise_matrix_to, scale};
use crate::orbit_flame::{blur, palette, splat};
use crate::scene::Scene;

#[derive(Clone, Debug)]
pub struct DensityFlameParams {
    pub width: usize,
    pub height: usize,
    pub samples: usize,
    pub seed: u64,
    /// Half-width of the luminous shell as a part of the visible height.
    pub thickness: f64,
    /// Depth of the sampled box relative to the visible height.
    pub depth: f64,
    pub exposure: f32,
}

impl Default for DensityFlameParams {
    fn default() -> Self {
        Self {
            width: 960,
            height: 540,
            samples: 2_000_000,
            seed: 1,
            thickness: 0.025,
            depth: 1.0,
            exposure: 5.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct DensityFlameImage {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
    pub accepted: usize,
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
    let mut marcher = Marcher::new(&calc, opt.seed as i32);
    crate::calc::statistics_off(true);
    let mut density = vec![0.0f32; pixels];
    let mut colour = vec![[0.0f32; 3]; pixels];
    let axes = normalise_matrix_to(1.0, &scene.vgrads);
    let aspect = opt.width as f64 / opt.height as f64;
    let half_y = 1.1 / scene.zoom.max(1e-30);
    let half_x = half_y * aspect;
    let half_z = half_y * opt.depth.clamp(0.01, 8.0);
    let shell = (2.0 * half_y * opt.thickness.clamp(1e-5, 1.0)).max(1e-12);
    let mut rng = SplitMix64(opt.seed);
    let mut accepted = 0usize;
    let tick = (opt.samples / 100).max(1);

    for sample in 0..opt.samples {
        let local = [
            rng.signed() * half_x,
            rng.signed() * half_y,
            rng.signed() * half_z,
        ];
        let mut pos = scene.mid;
        pos = add(pos, scale(axes[0], local[0]));
        pos = add(pos, scale(axes[1], local[1]));
        pos = add(pos, scale(axes[2], local[2]));
        let de = marcher.de_at_point(pos, false) * calc.step_width;
        let q = de.abs() / shell;
        if q.is_finite() && q < 3.5 {
            let weight = (-0.5 * q * q).exp() as f32;
            if weight > 0.002 {
                let x = (0.5 + local[0] / (2.0 * half_x)) * (opt.width - 1) as f64;
                let y = (0.5 + local[1] / (2.0 * half_y)) * (opt.height - 1) as f64;
                let angle = (local[1].atan2(local[0]) / std::f64::consts::TAU) as f32;
                let phase = (angle + 0.5 + 0.16 * (local[2] / half_z) as f32).rem_euclid(1.0);
                let col = palette(scene, phase);
                splat(
                    &mut density,
                    &mut colour,
                    opt.width,
                    opt.height,
                    x,
                    y,
                    weight,
                    col,
                );
                accepted += 1;
            }
        }
        if sample % tick == 0 || sample + 1 == opt.samples {
            progress(sample + 1, opt.samples);
        }
    }
    crate::calc::statistics_off(false);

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
            for k in 0..3 {
                linear[i][k] = colour[i][k] / d * light;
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
    })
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
