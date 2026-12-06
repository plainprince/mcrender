# Pixel-parity harness

Boots vanilla Minecraft (latest release, `26.3` by default) and this renderer at
the same resolution and GUI scale, drives a list of clicks/hovers/keys on the
vanilla side, captures every screen on both sides and compares them pixel by
pixel. Regions that are intentionally different (branding, splash, copyright,
toasts) are ignored; everything else is measured per screen region.

It is a normal `cargo test` target:

```
cargo test --test parity                       # fast unit checks only
cargo test --release --test parity -- --ignored --nocapture   # full run
```

`PARITY_ONLY=options` runs just the scenarios whose name contains it, which is
how the per-screen work below was iterated without booting vanilla per screen.
`PARITY_VERSION=latest` follows the release manifest, `PARITY_WORK` overrides
`parity/` (gitignored), and `cargo test --release --test parity -- --ignored
--nocapture` is exactly what `.github/workflows/parity.yml` runs under
`xvfb-run`.

Requirements: Java 25+ (what 26.3's metadata asks for), an X11 `DISPLAY` for
vanilla (headless boxes: `xvfb-run`), network access on the first run, and
`libX11`/`libXtst` (the harness calls them through `libloading`; no `xdotool`).
mcrender's own capture is headless (`--screenshot --backend software`).

## Scenarios

`scenarios.json` is the click list. Each entry is one capture:

* `steps` — what vanilla is driven with: `{"click": [x, y]}`, `{"move": [x, y]}`,
  `{"key": "escape"}`, `{"wait": 1500}` (milliseconds). Coordinates are GUI
  pixels and may use `w`, `h` and `+ - * / ( )`, e.g. `"w/2-51"`.
* `mcrender` — `{"screen": "options"}` / `{"cursor": [x, y]}` for mcrender's
  `--screen`/`--cursor`.
* `masks` — which section of `regions.json` measures the frame.
* `strict` — whether that section's thresholds fail the run. Screens whose
  layout legitimately differs between 1.20.1 and 26.3 are `strict: false`
  (report-only) with a `why`; the title screen and its hovers are strict.
* `render_only` — render mcrender's screen and check the PNG, without comparing
  it to vanilla. These are smoke tests that every menu page still draws.

Every scenario starts from the title: the harness presses Escape three times
before replaying its steps. The subpage clicks use 26.3's top-anchored options
grid (rows at GUI y 92/116/140/164/188), which fits both an 854x480 window and a
larger one; if a future version re-centres that grid, update the `y` values in
the `options-*` entries. Vanilla's window is found by `_NET_WM_PID` (never by
title, so a launcher instance on the same desktop can't be hit), the pointer is
moved and keys injected with XTest, and captures come from the game's own F2
screenshot so the comparison uses vanilla's real framebuffer. A tiling window
manager usually ignores resize requests; the harness reads the actual PNG size
and renders mcrender at exactly that size instead.

### World creation

`singleplayer` compares the Create World form that 26.3 opens when no level is
saved. The same harness now walks the form's own navigation and covers every
page underneath it:

* `createworld-world` / `createworld-more` click the World and More tabs
  (tab centres at `w/2-1` and `w/2+123`), so the seed group, `SwitchGrid` rows
  and the More tab's three buttons are captured.
* `createworld-customize-flat` cycles World Type to Superflat and opens
  Customize; `createworld-customize-biome` cycles four times to Single Biome.
  Both use the 220 px centred rows that `AbstractSelectionList` defaults to.
* `createworld-presets` continues from the flat editor into
  `PresetFlatWorldScreen` by clicking Presets at `(w/2+80, h-44)`.
* `createworld-gamerules`, `createworld-experiments` and
  `createworld-datapacks` click the More tab's three rows at y 91/119/147.

They use the `worldcreation` mask section, whose regions cover the tab strip,
both grid columns, the footer pair, the list rows, the preset rows and the
game-rule list. On the mcrender side the matching `--screen` names are
`createworldworld`, `createworldmore`, `customizeflat`,
`customizesinglebiome`, `presets`, `gamerules`, `experiments` and `datapacks`;
the sub-screen names push Create World (and, for `presets`, the flat editor)
underneath, so captures and Cancel follow the real navigation stack.

## Masks

`regions.json` has three sections, `title`, `worldcreation` and `screen`, holding masks and
reported regions in **GUI pixels** (`w`/`h` are the GUI size, simple arithmetic
allowed); they are multiplied by the capture's GUI scale.

* `ignore` entries are excluded from the pass/fail metrics and from the region
  stats: splash (random line, drawn rotated across the logo), branding, the
  copyright line and the top-right toast area. Each entry carries a `why`.
* `regions` are reported individually and the worst one is gated by
  `max_worst_region`, so a broken button row fails even though the panorama
  dominates the frame average.
* `max_mean_abs` / `max_bad_pct` gate the masked whole-frame numbers.
  `screen` has no thresholds: those screens are measured, not gated, while 26.3
  and this renderer still draw different layouts.

## Outputs

`parity/out/` (uploaded as a workflow artifact) holds, per scenario:

| file | meaning |
| --- | --- |
| `<scenario>-vanilla.png` | vanilla's own F2 screenshot |
| `<scenario>-mcrender.png` | this renderer's software capture, same framebuffer size |
| `<scenario>-diff.png` | amplified per-pixel difference; ignored pixels dimmed |
| `report.json` | every metric, plus the failure list |

Startup problems are visible in `parity/vanilla-gamedir/parity-launcher.log`
(vanilla's stdout) and the test prints a tail of it when the window or title
screen never appears.

## What it pins

* The version comes from Mojang's manifest (`PARITY_VERSION=latest` follows it),
  so the client jar, libraries, natives and asset index always match the
  release.
* Vanilla's `options.txt` is rewritten for every capture: GUI scale 2, panorama
  scroll speed 0 (`panoramaScrollSpeed`), menu blur 0, accessibility onboarding
  off, `en_us`, master/music volume 0, no fullscreen, no splash bob.
* mcrender is captured with `--time 0 --splash 0` and a matching `panoramaSet`
  (`26.3`), panorama speed 0, blur 0, GUI scale 2, software backend — the
  comparison is CPU-reference vs. vanilla's own GPU path.
* Vanilla's title panorama is a fixed 85° cube view (`CubeMap`), unrelated to
  the Options FOV; the renderer now uses the same constant, verified by the
  `title` scenario.

## Findings (821x894 GUI at scale 2)

With every fix below in place the title screen measures **0.22–0.47/255**
masked mean across runs (0.05–0.15% bad pixels): panorama 0.18–0.43, menu
buttons 2.3 (8.6 on the hover capture), the icon/options band 3.4, worst
region the edition badge at 9.1. The strict gate is `max_mean_abs 12`,
`max_bad_pct 45`, `max_worst_region 90`.

The harness caught three renderer bugs, all fixed rather than masked:

* The menu backdrop used the Options FOV instead of vanilla `CubeMap`'s fixed
  85°, putting the panorama at 29.3/255. Fixed in `app.rs`/`menu.rs`/`main.rs`;
  the FOV option no longer affects any menu frame.
* `--screenshot` ignored `--screen`: every menu capture was a byte-identical
  title screen. `main.rs` now renders menus through `app::render_still`, which
  uses the interactive renderer and converts `--cursor` to GUI pixels like the
  window loop does.
* The title screen still drew 1.20.1's layout: Options/Quit 13 px too high and
  two icon buttons beside them, instead of 26.3's centred row of three 20x20
  buttons (friends, language, accessibility) at `j+72` with Options/Quit at
  `j+96`. The three sprites now come out of the 26.3 jar with the other modern
  chrome. `options-row` went from 78.4 to 3.4/255 and `menu-buttons` from 24.4
  to 2.3.

Three more were found and fixed while matching the 26.3 options screens:

* Every non-title screen drew the panorama at full brightness. 26.3 renders it
  at 75 % (`Screen.renderBackground`'s 0.25 darkness) and only the title page
  shows it undimmed: on the Options capture vanilla is our pixel x 0.75
  everywhere (153 vs 204, 77 vs 103, 42 vs 31). `menu::draw_background` now
  passes 0.75 to the panorama. Options 27.7 → 1.4/255, Music & Sounds → 3.1,
  Play Multiplayer → 1.5, Create World → 1.2.
* The `Options...` page used 1.20.1's `height / 6 - 12` placement. 26.3
  top-aligns it: title at 12, FOV/Online at 29, grid rows at 91/115/139/163/187
  and `Done` at `height - 26`. The grid columns are also one pixel tighter than
  the sub-pages': 256/414 (centre-154/centre+4, an 8 px gap) instead of
  255/415. Options now measures 0.89/255 (0.54 % bad).
* `Accessibility...` drew a shortened list at the wrong height. It is now
  26.3's page: 25 rows at 37 with a 25 px pitch, the title at 12, the header
  separator at 31 and the Guide/Done pair at `height - 26`. That is 1.17/255
  (0.24 % bad) against vanilla. Menu Background Blur is vanilla's
  0..=10 option (`OFF`, `1` .. `10`), not a percentage.
* The title's icon row is at `j + 72`, the value `TitleScreen.init` produces
  (the last menu button's `j + 48`, then 24 for the row). Each 20x20 button
  holds its sprite shrunk by one texture pixel, anchored right-centre, which
  is the row that matched the capture.
* The bundled `en_us.json` was 1.20.1's. It is now 26.3's own file (8 559
  keys), which is what makes labels like "Closed Captions", "Hide Sky Flashes"
  and "Menu Background Blur" match the capture; every key this renderer looks
  up exists in it.
* Create World — what 26.3 opens from Singleplayer when no world is saved —
  is the one menu that draws its panorama undimmed and darkens only the tab
  content: the 24 px tab strip matches the title screen (42,66,42 in the
  capture), everything below it sits at 75 % brightness (a 25 % black quad),
  and the section's 2 px separator rides the tab row's bottom edge. Washing
  the whole page instead left it at 55 % of vanilla's brightness. 1.15/255
  with 0.97 % bad pixels. The `singleplayer` scenario compares it against
  `--screen createworld` instead of the world list.
* The title icon buttons sampled a fixed 16x16 UV rect, but 26.3's language and
  accessibility sprites are 15x15 (palette and gray+alpha). The icons were
  zoomed and the accessibility figure was cropped at its right edge; they now
  sample the natural texture size, which is what the `title` diff shows once
  the crops are put side by side.

The accessibility page is opened from the title's accessibility icon (third of
the three 20x20 buttons), the same button whose art was being cropped, so that
scenario now covers both.

## 26.3 geometry pass

Language, Resource Packs and Music & Sounds were still 1.20.1's layouts, and
the numbers said so (11.4 / 7.9 / 3.1). They are now transcribed from the 26.3
client's own code (`HeaderAndFooterLayout`, `AbstractSelectionList`,
`PackSelectionScreen`, `SoundOptionsScreen`, `JoinMultiplayerScreen`) rather
than from 1.20.1's coordinates:

* Language: 36 px header (title at 4, 200x15 search field at 17), list from 36
to `height - 53` with a per-list wash and separators 2 px outside it, 270 px
rows on an 18 px pitch starting 2 px into the list, labels centred on the
screen width, the 1 px `0xFF808080` selection border with a black interior,
  and the initial scroll computed in the list's own `height - 33 - 53` box.
  11.42 → 1.25.
* The language list was also sorted by display name. Vanilla's
`LanguageManager.getLanguages()` is a `TreeMap` keyed by locale code, so it
lists `en_gb`, `en_nz`, `en_pt`, `en_ud`, `en_us`, `enp`, `enws`. Fixing the
sort was most of that residual on its own.
* Resource Packs: 49 px header (title 4, drop hint 17, search 30), the
bold `Available` / `Selected` header underlined at `HEADER_Y + 8`, two 200 px
lists at `width/2 - 215` and `width/2 + 15` from 49 to `height - 33`, the
bold underlined header entry at 53, 36 px rows from 64 with 2 px of content
padding and the 157 px name/description column. 7.85 → 0.96.
* Music & Sounds: the title moved into the 33 px header (12) and the list to
37..`height - 33`; the footer's single `Done` is 200 wide. 3.07 → 1.18.
* Play Multiplayer: `JoinMultiplayerScreen` is a `HeaderAndFooterLayout(33,
60)`, so the title is at 12 and the server list runs from 33 to
`height - 60`. 1.53 → 1.01.
* Accessibility drew its separator at 24; its list starts at 33, so the
separator belongs at 31. 1.35 → 1.17.
* `Options...` still had Credits & Attribution in the telemetry cell. 26.3's
last row is Telemetry Data | Credits & Attribution, so `MCRender...` takes the
telemetry cell and Credits & Attribution stays in vanilla's. 0.74 → 0.66.

Closing the Resource Packs page makes 26.3 reload resources behind a flat red
Mojang splash that swallows every click, so whichever scenario followed it
captured the wrong screen (27/255 once, 183/255 another time). The harness now
probes with F2 until that field is gone (`support::is_loading_overlay`), walks
back to the title again, and runs `options-resourcepacks` last. Before this,
the accessibility reference was silently the title screen.

Remaining known gaps, reported but not gated:

* Video Settings is this renderer's own Sodium-style page, so its comparison
  scenario was removed; `screen-video` still renders it for review.
* The asset tree is the current release's (`download::VERSION = "26.3"`): the
  client jar supplies the bitmap font sheets, the widget sprites
  (`gui/sprites/widget/*`) and `lang/en_us.json`; the asset index supplies the
  other 144 locales, their names and regions (`pack.mcmeta`), the panorama,
  the sounds, the built-in packs and the unicode font
  (`font/include/unifont.json` plus the GNU Unifont hex archives). `assets/.version` rebuilds the tree when the version changes so
  old locales cannot linger. Every script 26.3 translates now draws, CJK and
  Hangul included; a name with no glyph at all falls back to its code.
* The Language and Resource Packs search fields (`gui.language.search`,
  `gui.packSelection.search`) are real `EditBox`es now. Both open focused —
  vanilla focuses them in `init`, which is why the highlighted border shows
  instead of the grey italic `Search...` hint — filter their list as you type
  (names and locale codes), reset the list to the top on every edit, keep the
  caret at the end of the value (an `_` there, a 1 px bar inside the text,
  `TextCursorUtils.extractAppendCursor` / `extractInsertCursor`), and give the
  focus up to whatever is clicked next, a language, a button or the void,
  just like any other widget in the Tab order.
* Multiplayer goes through 26.3's `SafetyScreen` ("Caution: Third-Party Online
  Play") unless `options.skipMultiplayerWarning` is set. Proceed stores the
  option and replaces the dialog with the server list, so Escape there returns
  to the title. The harness sets the option on both sides, which keeps its
  `multiplayer` scenario on the server list; `--screen warning` renders the
  dialog for review.
* The server list's `lanServer.scanning` header sits above the list with
  `LoadingDotsText`'s four frames (`O o o`, `o O o`, `o o O`, `o O o`), one
  every 300 ms, and is gone when the list has rows.
* `Controls...` is still this renderer's own key list rather than 26.3's
  controls screen, so it has no comparison scenario.
* `Minecraft Realms` opens a page that says "MCRender has no Realms support."
  (`--screen realms` renders it). Offline 26.3 instead opens a Realms screen
  that is only its title, the red "There is no realmsclient connection!" /
  "Check your internet connection!" pair and a 200x20 `OK` at `height - 52`;
  the purple diamond logo and the notification button appear only with a live
  Realms   connection, which this offline harness cannot capture. The title button is
  otherwise pixel-identical to vanilla, and it wears 26.3's own
  `icon/trial_available` indicator at its right edge: an 8x8 purple diamond,
  six frames of 8x8 stacked in the file, the first held 10 ticks and the rest
  stepped every 2 (`RealmsNotifications` only draws it while a live connection
  reports news; this build always does, so the `realms-diamond` mask covers it).
* Create World draws the same background as every other submenu — panorama
  under `menu_background` across the whole screen, tab strip included — and
  `tab_selected.png`'s transparent middle is no longer washed a second time:
  the open tab now measures 37.0/41.7 against vanilla's 37.0/41.7 instead of
  27.7/31.0 (44 % list wash) or 50/56 (no dimming at all). Opening the page
  also focuses the world-name box, as `CreateWorldScreen.init` does.
* GUI chrome follows the applied stack. `menu_background` (vanilla: black at
  25 %, which is why the panorama reads at 75 % under every submenu) is now
  blitted as its own 16x16 tile on a 32 px grid, so High Contrast turns whole
  backdrops black and Programmer Art turns them into dirt at that same 25 %;
  the title's three icon buttons, the checkbox and separator art follow the
  same override path (`reload_textures` re-resolved every held texture except
  the icon buttons before, so High Contrast's icons never appeared).
* The pack screen's `Available`/`Selected` underline starts one GUI pixel
  left of the first glyph column (measured: 536..643 against glyphs at
  538..641), and secondary text is `0xFFAAAAAA`, not `0xFF808080`: the handled
  captures put 6096 pixels at 170,170,170 where this renderer had 128,128,128.
* The worst title region is the edition badge at 9.1/255. Its texture is
  byte-identical to 26.3's and the best alignment is a zero offset, so the
  residual is resampling: the software backend filters the 4x logo textures
  bilinearly while vanilla mipmaps its `blur: true` textures on the 2:1
  downscale, which shows up as edge speckle on the logo and badge.

## Platform notes

* Mojang's `natives-linux` libraries are x86_64 only. On aarch64 the harness
  fetches LWJGL's `natives-linux-arm64` builds from Maven Central (the same
  substitution arm64 patched launchers make), falling back to upstream versions
  where a Mojang-patched build has no arm64 artifact (FreeType).
* Vanilla 26.3 asks for an OpenGL 4.x backend and, with some virtual GPUs, falls
  back to Vulkan; the workflow installs Mesa's lavapipe for that.
* Vanilla startup is slow under software rendering (~90 s here); timeouts are
  300–360 s and progress lines are printed so a hang is visible.
* Clicks use absolute root coordinates, so they assume a non-reparenting window
  manager (sway, Xvfb) — the environments this harness runs in.
