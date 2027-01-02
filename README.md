# EdgeSlicerRS

A 3D-printing slicer written in Rust: the next [EdgeSlicer](https://github.com/aceRage/EdgeSlicer), with a fast new engine and a new desktop app for Windows and macOS. It opens the same projects and uses the same printer, filament and process presets. The original EdgeSlicer stays the main product until this one is proven on real printers.

![Prepare: two models on the plate of a Snapmaker U1, with four filaments](docs/images/prepare.webp)

## Download

**[Newest nightly build](https://github.com/aceRage/EdgeSlicerRS/releases/tag/nightly)** for Windows 10/11 (x64) and macOS (Apple silicon). The release page says how to start it.

> [!WARNING]
> This is early software and has been tried on few printers. Look through the G-code in Preview before you print it, and watch the first layers.

## What's New

**January 2027**

- **A Home page.** The app starts with your recent projects, each with its picture, and a saved project carries a picture of every plate. Preferences can start it on Prepare instead.
- **A Library of your models.** Home has a second page: pick the folders you keep your models in, and every 3MF, STL, STEP, OBJ and AMF in them shows with a picture, to filter, search and open. Nothing in the folders is changed.
- **A print history.** Home has a third page with everything you sent to a printer, whichever project it came from: by day, by printer, with time and filament, to search and sort. The latest 100 are kept; Preferences > Printers & Network > "Prints to keep" changes that. With "Store G-Code Files" on there, a copy of the G-code is kept too, to open in the preview again.
- **More in Preferences.** The size of the text, 12-hour clock times, how many projects stay open, which filaments and process are offered, a frame rate limit, and how the tool panels look.
- **Settings in a window of their own.** Filament and printer settings float over the plate, where you can move and size them, and the sidebar stays in use.
- **A tidier sidebar.** Sections are more compact, and can be dragged beside the 3D view. Settings pages can show as icons.
- **Fewer interruptions.** A project with presets of its own opens without a popup; what was changed is said in a small notice in the corner.
- **A smoother Preview.** Curved surfaces no longer show rings and blotches, and large prints turn more quickly.
- **Export as STEP.** Parts that came from a STEP file keep their exact surfaces.
- **Flashforge printers.** Send a plate to a Creator 5 or Creator 5 Pro with LAN-only mode on, and pick the slot for each filament. Device shows and controls the printer, with its camera, slots and files.
- **Creality K3.** Send a plate to a K3, K2 or K1, pick the CFS slot for each filament, and fill the project's filaments from the CFS. Device shows the printer, its nozzles, CFS and files, and can pause, stop, heat the bed and switch the lamp.
- **Caught up with EdgeSlicer 2.4.9.15**, its newest slicing changes included.
- **Realistic View shows.** It casts shadows and darkens creases as soon as it is on, and is in Preview's View menu too.
- **Better Copy and Mirror modes** on printers with two independent heads, and automatic brims that go by what really stands on the bed.

**December 2026**

- **Mobile Hub.** Connect the EdgeSlicer phone apps to see your printers and cameras, pause or stop a print, skip objects and get notifications, at home or away. It also runs [without the desktop app](docs/HUB.md).
- **New tools:** split a model to fit the printer, turn a picture into an object or into coloured parts, and paint that stays on a part when it is cut or simplified.
- **Costs.** Your own filament prices, machine rates, fees and markup for each print.
- **Calibration results** can be saved straight into a preset.
- **Shorter right-click menus**, in sections.

## Screenshots

**Preview**: the print as it will be laid, with time, filament and cost.

![Preview of a sliced plate, coloured by filament](docs/images/preview.webp)

**Color painting**: paint a model with the filaments of the project.

![The color painting tool on a model](docs/images/paint.webp)

**Filament and printer settings**: in a window over the plate.

![The settings of a filament in a window over the plate](docs/images/settings.webp)

**Device**: camera, temperatures, controls and filaments of one printer.

![The Device page of a Snapmaker U1 that is printing](docs/images/device.webp)

**Printers**: every printer at a glance.

![The Printers page with three printers](docs/images/printers.webp)

<sub>The printers in these pictures are stand-ins. Models: 3DBenchy, and the Stanford Bunny from the Stanford Computer Graphics Laboratory.</sub>

## Known Issues

- **Bambu Lab printers:** slicing and exporting work, but sending a print and the Device page need the UltraNet bridge, which is not in the nightly builds.
- **Some settings have no effect yet.** They are marked "Not followed" in the settings, and Preview names those your print asks for.
- **Results can differ from EdgeSlicer.** The order of the filaments and the prime tower in particular: this engine often needs fewer filament changes.
- **From the phone** you cannot slice or reprint yet, and only one Bambu Lab camera plays at a time.
- **EdgeSlicer and EdgeSlicerRS at once:** signed in to the same Snapmaker account they can disconnect each other. Use one at a time.
- **Not here yet:** export as Draco (DRC), fillets and rounded edges on CAD parts, quad remesh, QR codes and barcodes, painted insets, and editing a part in Blender or FreeCAD.
- **No builds** for Linux or for Macs with an Intel processor.

Found something else? [Open an issue](https://github.com/aceRage/EdgeSlicerRS/issues).

## For developers

| | |
| --- | --- |
| [Building and running](docs/BUILDING.md) | The commands for the app, the command line and the tests |
| [Layout](docs/LAYOUT.md) | What each crate and folder is |
| [The engine](docs/ENGINE.md) | What is done, how, and where it differs from EdgeSlicer on purpose |
| [The desktop app](docs/DESKTOP.md) | Its pages, and the test copies an agent can drive |
| [The Mobile Hub](docs/HUB.md) | The hub for the phone apps |
| [Comparing with EdgeSlicer](docs/COMPARING.md) and [print time](docs/PRINT_TIME.md) | How results are checked, and what was found |

## Licence

AGPL-3.0, the same as EdgeSlicer, so algorithms may be ported from it.
`vendor/cpp_map` is another's work under MIT or Apache-2.0 and
`vendor/boostvoronoi` another's under the Boost Software License 1.0,
which this licence can take in; the texts are kept beside them.

The desktop app's translations (`apps/desktop/src/api/i18n/*.json`) are
made by `tools/make_translations.py` from the reference's catalogs
(`reference/EdgeSlicer/localization/i18n/<language>/*.po`), the work of
EdgeSlicer's, OrcaSlicer's, Bambu Studio's and PrusaSlicer's translators.
The catalogs carry no licence of their own: their headers say they are
"distributed under the same license as the PACKAGE package", which is
EdgeSlicer's AGPL-3.0 (`reference/EdgeSlicer/LICENSE.txt`), this
repository's own.
