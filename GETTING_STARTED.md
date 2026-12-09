# Getting started with mb3d-rs

mb3d-rs is a Rust port of [Mandelbulb3D](https://github.com/thargor6/mb3d)
(MB3D). It has a Windows desktop program, **Mandelbulb3D**, and a Windows/Linux
command-line renderer, **mb3d**. They need no installation.

## 1. Get the program

On Linux, this line runs the script [download.sh](download.sh),
which downloads the latest release into `~/mb3d-rs` (the script is also in
the program's folder; run it again to update):

```sh
curl -fsSL https://raw.githubusercontent.com/SRathinaGiri/mb3d-rs/master/download.sh | sh
```

Then run it with `~/mb3d-rs/mb3d --help`.

On Windows, download
[mb3d-rs-windows-x64.zip](https://github.com/SRathinaGiri/mb3d-rs/releases/latest/download/mb3d-rs-windows-x64.zip)
from the [releases](../../releases) page (older versions are there too),
unpack it and start `Mandelbulb3D.exe`.

## 2. Get MB3D's formulas and maps

The release archives are laid out like a Mandelbulb3D installation, with
the whole original Mandelbulb3D repository (from
[thargor6/mb3d](https://github.com/thargor6/mb3d), see `MB3D-SOURCE.txt`):

```
Mandelbulb3D.exe      the Windows program with MB3D's windows
mb3d(.exe)            the command line renderer
M3Formulas/           MB3D's formula files
M3Maps/               maps for light maps, colour maps and backgrounds
M3Parameter/          80 example parameter files
EM_JIT_M3Formulas/    more JIT formulas
History/              parameters of every "Calculate 3D" (as in MB3D)
Meshes/               meshes from BTracer2
BigRenders/           big renders
ShaderCache/          the graphics driver's compiled shaders (Linux; made on the first calculation)
MB3D-sources/         MB3D's Delphi sources and project files
README-MB3D.md, README_1.*.txt, CHANGELOG.txt, License.txt   MB3D's documents
```

Nothing else is needed: the program finds the formulas and maps next to
itself.

### Where mb3d looks for them

Formulas or maps kept somewhere else (for example in an existing MB3D
installation) can be added with options; `mb3d` searches, in this order:

| what | searched in |
|---|---|
| formulas | `--formulas DIR` (may be repeated), `$MB3D_FORMULAS` (a path list), `./M3Formulas`, your own `M3Formulas` (`~/.local/share/mb3d-rs`, on Windows `%APPDATA%\mb3d-rs`: newer formulas there replace the shipped ones), `M3Formulas` next to the program, a system-wide installation's (`/usr/local/share/mb3d-rs`, `/usr/share/mb3d-rs`), next to the parameter file's folder, `~/mb3d-rs/M3Formulas` |
| maps | `--maps DIR`, `$MB3D_MAPS`, `./M3Maps`, your own `M3Maps` (the same folder as above), `M3Maps` next to the program, a system-wide installation's, `M3Maps` next to every formula folder |

In Mandelbulb3D, *Prefs ▸ Ini dirs* sets the folders, as in MB3D. They are
kept in `Mandelbulb3D.ini`: next to the program when its folder can be
written (the release archives, MB3D's way), otherwise in your settings
folder (`~/.config/mb3d-rs`, on Windows `%APPDATA%\mb3d-rs`), for example
with a distribution package. `MB3D_PORTABLE=1` or `0` chooses one way.

## 3. The Windows Mandelbulb3D program

On Windows, start `Mandelbulb3D.exe` in the unpacked folder (double-click it),
or from a terminal in that folder,
optionally with a parameter file:

```sh
cd ~/mb3d-rs
./Mandelbulb3D
./Mandelbulb3D "M3Parameter/6 AM - Torii temple.m3p"
```

The windows are MB3D's own (made from its form files), so MB3D's
tutorials apply. A short tour:

* **Main window:** the buttons at the top open parameters (`.m3p`,
  `.m3i`, text from the clipboard), save them and save pictures, and open
  the other windows: *Formulas*, *Lighting*, *Postprocess*, *Navigator*,
  *Animation*, *BTracer2*, *MutaGen*, *ZBuf16Bit*, *HMapGen* and the tools
  (batch, voxel export, big renders, Monte Carlo). On the right are the
  position, rotation, image size, the quality presets and *Calculate 3D*;
  below the image the mouse modes (2D zoom, X/Y, Z, get position) and the
  rotation buttons.
* **Navigator:** its own window and preview; walk with the keys (W/S,
  A/D, E/C, arrows) or the mouse (hold the right button to look around),
  then *View to main*.
* **Lighting:** changes repaint the calculated image right away; the
  presets and the palette are at the top.
* **Prefs ▸ Visual themes** chooses the look: MB3D's Glossy and Windows
  looks and six more (Daylight, Ember, Forest, Graphite, High contrast,
  Midnight); *Interface size* there makes every window larger or smaller
  (75 to 200 %, on top of the system's scaling).
* **Keys:** Ctrl+1 to Ctrl+7 bring the windows to the front, Ctrl+W closes
  one; in the main window Ctrl+O opens parameters, Ctrl+S saves them,
  Ctrl+Shift+S saves the picture, F5 calculates or stops, Ctrl+Z and
  Ctrl+Y step back and forward through the calculated parameters. *Prefs
  ▸ Hotkeys* changes them.
* **Language:** the badge at the right end of the title bar shows the
  interface language; click it to choose another or to create the file
  of your own translation.

Every change marks the image as old; *Calculate 3D* calculates it at full
size. After that, changes in the Lighting window only repaint it and changes
of shadows or ambient occlusion only redo those, as in MB3D. *Save pic*
saves it reduced by the viewing scale (1:2 and 1:3 are anti-aliased).

## 4. The command line

Open a terminal in the program's folder (`cd ~/mb3d-rs` on Linux). On
Windows, open a command prompt in the unpacked folder and type `mb3d`
(`.\mb3d` in PowerShell) instead of `./mb3d`.

```sh
./mb3d "M3Parameter/6 AM - Torii temple.m3p" -o torii.png            # full size
./mb3d "M3Parameter/6 AM - Torii temple.m3p" --scale 0.25 -o small.png
./mb3d -s dof=sorted -s dof_focus=0.6 -o dof.png                       # the built-in Mandelbulb
./mb3d batch M3Parameter --scale 0.2 -o previews                       # a folder
./mb3d animate flight.m3a                                              # MB3D animation
./mb3d montecarlo scene.m3p --rays 64 -o mc.png
./mb3d mesh scene.m3p -o object.stl
./mb3d --help                     # all options; also ./mb3d animate --help, ...
```

Parameters copied from a forum post (`Mandelbulb3Dv18{...}`) can be saved
into a text file and opened like a `.m3p`.

## 5. When something is missing

* *formula 'xyz' not found*: the formula folder is not found; see step 2,
  or add `--formulas path/to/M3Formulas`.
* *map N not found*: the same for `M3Maps` (`--maps`).
* A file renders, but looks different from MB3D: please open an issue with
  the parameter file (README ▸ "Good to know" and docs/TECHNICAL.md ▸ "Known differences" list what is not ported).

## 6. Building from source

Only needed if you want to change the program. With
[Rust](https://rustup.rs) (stable):

```sh
git clone https://github.com/thr32423/mb3d-rs
cd mb3d-rs
cargo build --release          # target/release/Mandelbulb3D and target/release/mb3d
```

The programs built this way have no formulas or maps next to them: get
MB3D's folders with `git clone https://github.com/thargor6/mb3d` (or use
an existing MB3D installation) and copy `M3Formulas` and `M3Maps` next to
the programs, or pass `--formulas` and `--maps`.
