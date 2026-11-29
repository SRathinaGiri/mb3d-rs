# Fern Fractals: Mandelbulb3D on the iPad

<img src="../ios/App/Assets.xcassets/AppIcon.appiconset/AppIcon-1024.png" alt="Fern Fractals icon" width="128" align="right">

**Fern Fractals** is the iPad version of
[mb3d-rs](https://github.com/thr32423/mb3d-rs). It uses the same rendering
engine as the desktop program, with a user interface made for the iPad:
open a Mandelbulb3D scene, move through it with your fingers, change the
formulas, lights and colours, and render.

It is free, has no ads, collects no data and works without a network
connection.

**[Try it on your iPad with TestFlight](https://testflight.apple.com/join/YhebhJVz)**

![Coral dusk](img/fern/scene-coral-dusk.jpg)

## How to join the test

1. Open the link on your iPad: <https://testflight.apple.com/join/YhebhJVz>
2. If you do not have it yet, install Apple's free **TestFlight** app from
   the App Store (the page links to it).
3. Tap **Accept**, then **Install**. Fern Fractals appears on your home
   screen like any other app.

You need an iPad with iPadOS 17 or later. TestFlight builds expire after 90
days; TestFlight offers each new version as it comes out.

## What it can do

![Dunes](img/fern/scene-dunes.jpg)

- **Open your scenes**: Mandelbulb3D parameter files (.m3p) and pictures
  (.m3i) from the Files app, the examples that come with the app, or MB3D
  text pasted from the forums.
- **Fly through them**: one finger looks around, two fingers slide, a
  pinch flies forward and back, a twist rolls; a double tap flies to what
  you tapped, a single tap sets the focus. Mouse, trackpad and Apple
  Pencil work too.
- **Change everything**: up to six formulas with their values, Julia mode,
  cutting planes; lights, palette, fog, shadows, ambient occlusion,
  reflections, depth of field, ground and water, clouds, materials, and
  finishing (exposure, glow, contrast, vignette).
- **Variations**: a grid of 15 random variations of your scene; tap one and
  the next generation grows from it.
- **More ways to render**: Monte Carlo (path traced) pictures, stereo pairs
  and 360° panoramas, the Droste effect, animations saved as MP4, and 3D
  models (USDZ to view in AR, OBJ, PLY, STL).
- **Your own formulas**: .m3f formula files from the Files app.
- **Save and share**: scenes as .m3p, pictures to Photos or to any app.
- **17 languages**, the same as the desktop program.

| Lighting | Colours |
|---|---|
| ![Lighting settings](img/fern/lighting.jpg) | ![Colour settings](img/fern/colours.jpg) |

| Effects | Variations |
|---|---|
| ![Effects settings](img/fern/effects.jpg) | ![Variations](img/fern/variations.jpg) |

## Good to know

- This is a test version. Please send feedback, crashes and ideas through
  the TestFlight app (take a screenshot and share it with TestFlight) or by
  opening an [issue on GitHub](https://github.com/thr32423/mb3d-rs/issues).
- Big pictures and Monte Carlo renders take longer than on a desktop
  computer, partly because iPadOS does not let apps compile formulas while
  running, as the desktop program does.
- Scenes made on the iPad open in the desktop program and in the original
  Mandelbulb3D, and the other way round.
- Privacy: the app collects nothing. See the
  [privacy page](ORBIT_TRAP_PRIVACY.md).

Fern Fractals is free software under the GNU Lesser General Public License
2.1, as Mandelbulb3D is. The source code is in this repository, in the
[`ios`](../ios) folder.
