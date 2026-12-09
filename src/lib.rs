//! # mb3d – a Rust port of Mandelbulb3D
//!
//! The code is safe Rust: `unsafe` is allowed only where Rust has no safe
//! way (calling a C library: `oidn`; calling code compiled at run time:
//! `x86::clif_jit` and its callers), each place marked `#[allow(unsafe_code)]`
//! with the reason.  Anything else needs a discussion first.
//!
//! A port of [Mandelbulb3D](https://github.com/thargor6/mb3d)
//! (Delphi, by Jesse/"MB3D" and contributors): the core distance-estimation
//! renderer with the built-in formulas, alternating hybrids, MB3D's camera
//! model and ray marcher, normals, colouring and the basic light model.
//!
//! Module map (Rust module <- original Delphi unit):
//!
//! | module      | ported from                                         |
//! |-------------|-----------------------------------------------------|
//! | `math`      | Math3D.pas                                          |
//! | `formulas`  | formulas.pas, CustomFormulas.pas (internal formulas)|
//! | `iteration` | formulas.pas (`doHybridPas*`), TypeDefinitions.pas  |
//! | `scene`     | TMandHeader10 / HeaderTrafos.pas defaults           |
//! | `calc`      | HeaderTrafos.pas (`GetMCTparasFromHeader`), Calc.pas, CalcThread.pas |
//! | `lighting`  | HeaderTrafos.pas (`MakeLightValsFromHeaderLight`), LightAdjust.pas, PaintThread.pas |
//! | `render`    | Calc.pas (`CalcMandT`), PaintThread.pas (`PaintRows`) |
//! | `m3p`       | FileHandling.pas (`LoadParameter`): binary .m3p files |
//! | `m3p_old`   | FileHandling.pas (`ConvertHeaderFromOldParas`): parameters before MB3D 1.6 |
//! | `m3f`       | CustomFormulas.pas: .m3f custom formula files       |
//! | `x86`       | IA-32 interpreter/compiler for the formula machine code |
//! | `custom`    | memory layout + calling convention for .m3f formulas |
//! | `anim`      | Animation.pas, Interpolation.pas: keyframes and interpolation |
//! | `animfile`  | Animation.pas (`LoadAni`, save): .m3a files, .m3k text format |
//! | `batch`     | BatchForm.pas: batch rendering of parameter files |
//! | `frames`    | Animation.pas (`Timer2Timer`), Mand.pas (`DoSaveAniImage`): frame rendering, output files |

#![deny(unsafe_code)]

pub mod anim;
pub mod api;
pub mod autopilot;
#[cfg(feature = "gui")]
pub mod app;
pub mod appdirs;
pub mod crash;
pub mod animfile;
pub mod batch;
pub mod bench;
pub mod calc;
pub mod camera_file;
pub mod checkpoint;
pub mod clouds;
pub mod cone;
pub mod curves;
pub mod custom;
pub mod deao;
pub mod glow_shell;
pub mod denoise;
pub mod detail;
pub mod droste;
pub mod earlier;
pub mod emission;
pub mod subsurface;
mod svec;
pub mod experimental;
#[cfg(feature = "oidn")]
// Intel Open Image Denoise is a C library: its calls are unsafe by Rust's definition
#[allow(unsafe_code)]
pub mod oidn;
pub mod glow_common;
pub mod inverse_points;
pub mod orbit_trails;
pub mod dof;
pub mod exr;
pub mod finish;
pub mod formula_book;
pub mod formulas;
pub mod frames;
pub mod gbuffer;
pub mod gif;
pub mod history;
pub mod json;
pub mod log;
pub mod mandelbulber;
pub mod noise;
pub mod mcp;
pub mod navigate;
pub mod serve;
#[cfg(feature = "gpu")]
pub mod gpu;
pub mod image;
pub mod items_left;
pub mod iteration;
pub mod jit;
/// The Pascal formulas compiled with Cranelift (calls of the compiled code
/// are unsafe by Rust's definition, as in `x86::clif_jit`)
#[cfg(jit)]
#[allow(unsafe_code)]
pub mod jit_pascal;
/// The Pascal formulas translated to WGSL for the graphics card
#[cfg_attr(not(feature = "gpu"), allow(dead_code))]
pub mod jit_wgsl;
pub mod jpeg;
pub mod lighting;
pub mod m3f;
pub mod m3p;
pub mod m3p_old;
pub mod maps;
pub mod mc;
pub mod mclut;
pub mod mesh;
pub mod mutagen;
pub mod math;
pub mod png;
pub mod reflect;
pub mod remote;
pub mod render;
pub mod scene;
pub mod scene_diff;
pub mod share;
pub mod splat;
pub mod texture;
pub mod ssao;
pub mod ssao15;
pub mod swarm;
pub mod sync;
pub mod video;
pub mod vr;
pub mod vollight;
pub mod voxel;
pub mod water;
pub mod water_layer;
pub mod x86;
#[cfg(feature = "gui")]
pub mod vcl;

pub use formulas::Formula;
pub use render::{render, RenderResult};
pub use scene::Scene;
