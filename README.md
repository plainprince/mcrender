# mcrender

A pixel-accurate reimplementation of the Minecraft: Java Edition **26.3**
title screen and menus in Rust, with switchable graphics backends.

The GUI is authored once as a backend-agnostic draw list (textured quads plus
one panorama command); every backend consumes the same list, so the layout,
text and panorama stay consistent everywhere. Screens are built from a small
vanilla-style widget layer (buttons, cycle buttons, sliders, clipped lists),
so a new menu is layout plus actions rather than custom drawing code.

## First launch

A fresh checkout contains no Mojang art. The first start opens a
**Downloading Assets** screen and fetches, straight from Mojang's public
servers, everything the menu draws:

- the current release's client jar (bitmap font sheets, GUI widget sprites,
  splash text, pack icon) and that version's asset index (title panorama,
  overlay, every language file, the pack metadata that names the locales, the
  menu's `sounds.json`, the GNU Unifont archives behind the unicode font,
  button click and menu music),
- the two built-in packs `high_contrast` and `programmer_art`, from the
  index's `minecraft/resourcepacks/*.zip`,
- the menu chrome the jar does not carry (list wash and the two separators)
  and the extra 1.20.1 / 1.21.1 panorama sets from those versions.

`assets/.version` records which game the tree came from. A tree built by
another version is dropped and rebuilt, so a locale the new release no longer
ships cannot linger in the language list.

The screen has a progress bar, a file counter and a percentage. A failed
download explains itself, `R` retries (force-repairing half-written files) and
`Escape` quits. Downloads land in the game's own `assets/` layout, with the client jar
cached in `.mcrender-cache/`, so a complete tree means no network on later
starts. The MCRender page can repair or re-download the set
at any time. There is no Python helper to run.

When the download finishes the game asks how to play: start an offline account
(a username; the UUID is generated from it the way offline launchers do) or
sign in with Microsoft. There is no skip, because a player without an account
has no identity; the same chooser stays available from
`Options > MCRender > Accounts`.

## Backends

| Flag | Implementation |
| --- | --- |
| `auto` | Windows: D3D12 → Vulkan → OpenGL 4.x → 3.3 → 2.1 → software. Linux: Vulkan → OpenGL 4.x → 3.3 → 2.1 → software. macOS: Metal → OpenGL 4.x → 3.3 → 2.1 → software. The first backend that initialises wins; fixed-function GL 1.x is never selected automatically. |
| `vulkan` | wgpu 24, Vulkan. |
| `d3d12` | wgpu 24, Direct3D 12 (Windows). |
| `metal` | wgpu 24, Metal (macOS). |
| `gl4` | OpenGL 4.6 → 4.5 → 4.3 → 4.1 core, GLSL 330 core. |
| `gl3` | OpenGL 3.3 core (GLSL 330) or 3.0 (GLSL 130). |
| `gl2` | OpenGL 2.1 (GLSL 120), or GLES 2.0/3.x (GLSL ES 100/300). |
| `gl1` | Fixed-function pipeline (OpenGL 1.x and GLES 1.1): client-side vertex arrays, no shaders at all. Not available on macOS: Apple's fixed-function path is broken, so Video Settings hides it and `--backend gl1` fails there. |
| `gl` | CLI-only generic fallback: desktop 4.6 → 3.3 → 2.1, then GLES 2.0/1.1, then desktop 1.2 (fixed function). The Video Settings page lists `gl4`/`gl3`/`gl2`/`gl1` separately instead. On macOS the chain stops at 2.1 (no EGL, no working fixed function). |
| `software` | CPU rasteriser, the reference used for verification. |

OpenGL contexts are created with glutin; rendering uses glow plus the legacy
matrix/client-array entry points (`glOrtho`, `glVertexPointer`, …) fetched
straight from the driver for the fixed-function path. The wgpu backends start
from baseline WebGPU limits and then widen them to the adapter's real texture
limits, so 4K surfaces work while old drivers still initialise; they choose a
non-sRGB surface/texture format so blending happens in the same space as
vanilla OpenGL, and they request the high-performance adapter, so a Mac with an
discrete GPU renders Metal on the discrete one instead of the integrated one.

The wgpu backends draw into a texture of their own and copy it into a drawable
only when a frame is presented; the OpenGL and software backends split draw and
present the same way. Every drawn frame is presented exactly once, like a
`SwapInterval(0)` OpenGL swap, and whatever the surface does about that paces
the loop: a surface that blocks on a drawable (macOS hands out three and waits
for the window server) settles at the display's refresh rate, while one that
never blocks (Vulkan mailbox, OpenGL without vsync) reports the loop's own
rate. Spacing the presents out on a hand-built schedule does not show more
frames: on Metal it only moves the presents off the commit window, which the
compositor draws as judder.

`MCRENDER_TRACE=1` prints the adapter the wgpu backend picked, the surface's
formats and present modes, the cost of drawing a frame, and one line per slow
present with the time spent acquiring the swapchain image, copying the frame
into it and presenting. That separates a presenter/driver stall from the cost
of rendering, which is the first thing to check when one wgpu backend is slower
than OpenGL:

```sh
MCRENDER_TRACE=1 cargo run --release -- --backend metal --bench 6
```

### Settings, language and widgets

`options.txt` next to the assets is read and written in vanilla's format for
the keys this renderer implements:

```
guiScale:0            # 0 = auto, otherwise 1..max
maxFps:120            # 10..260, 260 = Unlimited
enableVsync:true
fov:70                # 30..110; 70 = Normal, 110 = Quake Pro
panoramaSet:26.3      # 26.3 (current) | 1.21.1 | 1.20.1 (config only for now)
panoramaSpeed:1.00    # 0..1 multiplier; 1.00 = 100% = 2 deg/s (Accessibility)
menuBlur:50           # 0..100 backdrop blur; 0 = no blur (Accessibility)
chatDelay:0.0         # 0 = None, then 1/2/3 seconds (Accessibility)
notificationDisplayTime:1.0  # 0.0..2.0; 1.0x is centred (Accessibility)
debug:false           # the --debug overlay (Video Settings -> General)
soundCategory_master:1.00  # 0..1, one line per SoundSource, in vanilla's
                           # order; a category is multiplied by Master and
                           # MASTER itself is not
soundCategory_music:1.00
soundCategory_voice:1.00
lang:en_us
resourcePacks:["vanilla","file/Fresh.zip"]  # applied packs, lowest priority first
graphicsBackend:auto  # auto | software | vulkan | d3d12 | metal | gl | gl4 | gl3 | gl2 | gl1
disabledBackends:     # comma-separated backends that failed to start
```

* `Options...` follows 26.3's layout: the title is at `y = 12`, the FOV slider
  and `Online...` at `y = 29`, and the two-column grid at `y = 91` with 24 px
  pitch (150x20 widgets at centre-154 and centre+4, an 8 px gap). The grid is
  Skin Customization | Music & Sounds, Video Settings | Controls, Language |
  Chat Settings, Resource Packs | Accessibility, and MCRender... | Credits &
  Attribution: 26.3's last row is Telemetry Data | Credits & Attribution, so
  this renderer's own page takes the telemetry cell and Credits & Attribution
  stays where the game draws it. `Done` is 200x20 at `height - 26`, matching
  the measured capture. Music & Sounds, Video Settings,
  Language, Accessibility and Resource Packs open a real screen; Skin
  Customization, Controls, Chat Settings and Credits & Attribution open a
  titled "not implemented" page instead of only logging the click. The labels
  are the buttons' own keys (`options.accessibility`, `options.chat`, ...), so
  they carry vanilla's trailing `...`.
* Every non-title screen renders the menu panorama at 75 % brightness, as
  26.3's `Screen.renderBackground` does; the title is the only page that shows
  it undimmed.
* `Accessibility...` is 26.3's page rather than a shortened list: all 25 rows
  (Narrator, Controls..., Closed Captions, High Contrast, menu blur, text and
  chat opacity, line spacing, chat delay, notification time, view bobbing,
  distortion/FOV/darkness effects, damage tilt, glint speed and strength, sky
  flashes, monochrome logo, panorama speed, splash texts, narrator hotkey,
  minecart rotation, contrast outlines) in the 150 px columns at 37 and a
  25 px pitch, with the title centred in the 33 px header at 12, the header
  separator at 31 (2 px above the list, like every other `OptionsList`) and
  Accessibility Guide | Done at `height - 26`. Subtitles, High Contrast, menu
  blur, chat delay, notification time and panorama speed are live; the other
  rows draw vanilla's values and open a "not implemented" page when used.
* `assets/minecraft/lang/en_us.json` is 26.3's own language file, so labels
  match the game verbatim ("Closed Captions", "Hide Sky Flashes", "Menu
  Background Blur", ...).
* Every page below `Options...` uses the modern section chrome: a 33 px
  header, a 33 px footer, the `gui/menu_list_background` wash over the option
  list's own bounds (`y = 33` to `height - 33` for a full-width `OptionsList`)
  and 2 px separators blitted 2 px above and below them (`y = 31` and
  `height - 33`). The list wash is what vanilla 1.20.5+ draws, and High Contrast
  replaces it with opaque black. It is tiled at 32 px like vanilla's
  `blit(..., 32, 32)`, so Programmer Art's opaque dirt list background
  stays a fine dirt section instead of one giant stretched tile, and the
  header and footer strips keep the same dirt as the un-sectioned Options
  page. `HeaderAndFooterLayout` centres the 9 px title in the 33 px header, so
  it sits at `y = 12`, and `OptionsList` starts its first row 4 px below the
  list's top edge (`y = 37`), rows 25 px apart. Accessibility and Video each
  have two 150x20 footer buttons at `height - 27` (Guide | Done and Apply |
  Done); a page with the default footer has one 200x20 `Done` at the same
  height. `Language...` and `Resource Packs...` set their own header and
  footer heights (below). On the tabbed pages (Video Settings, MCRender and Create New
  World) the tab row is flush against the top of the screen and stands in for
  the title: the header separator is split around it, the page below is the
  dimmed panorama exactly like the Create New World body (a second section wash
  would make the open tab lighter than its page), and the footer line sits two
  pixels above the 33 px footer with the buttons at `height - 28`. The tabs are
  26.3's `MenuTabBar`: `min(400, width) - 28` px wide and 24 px tall, centred
  with `roundToward(exact, 2)` and even widths that add up to the bar. Each tab
  is a 130x24 `gui/sprites/widget/tab` nine-slice with 2 px sides and a
  rounded 2 px top, open at the bottom; the selected tab lets the page itself
  show through that outline so it joins the page, while the other tabs keep the
  dark tab fill. Only hovering brightens a tab's outline
  (keyboard focus does not); the selected tab also draws 26.3's one-pixel
  white focus underline two pixels above its bottom edge, as wide as its
  label (up to width minus four). The header separator stops two pixels above
  the tab bottom and is split
  around the bar, so it is only visible beside it. The tab labels are centred
  in the tab, shifted one pixel down, and three pixels lower when
  unselected. Select World and Play Multiplayer draw the same section at
  vanilla's `AbstractSelectionList` bounds (Select World `y = 48` to
  `height - 64`, Play Multiplayer `y = 32` to `height - 64`); their rows are
  still empty.
* `Video Settings...` is a custom Sodium-style page instead of vanilla's
  immediate-apply rows: two tabs (`General`, `Graphics`) in the Create New
  World tab strip and the controls below them. `Apply` and `Done`
  sit together in the footer. Values are staged in a copy of the settings and only written
  when the page is applied; `Esc` discards the staged values. `Apply` keeps
  the page open, while `Done` applies and closes it.
* `General` pairs GUI Scale | Max Framerate and VSync | Debug as two 150 px
  columns (the same left/right cells the other menus use); `Debug`, the
  `--debug` overlay toggle, applies at once instead of waiting for `Apply`.
  `Graphics` cycles the backend at full width, with every OpenGL generation listed separately (`OpenGL 4.6`, `3.3`,
  `2.1`, and `1.x (fixed)`), so the fixed-function path is opt-in and never
  hides behind a generic "OpenGL" entry. The FOV slider lives on Options and
  stores vanilla's in-game camera FOV; it never changes the menu backdrop,
  because vanilla's `CubeMap` is a fixed 85 degree projection and this
  renderer has no world camera to apply the option to yet. The panorama
  selector is gone for now; per-client panoramas will come back through
  resource packs.
* `Accessibility...` opens from the Options grid or the title accessibility
  icon and is 26.3's page: 25 widgets in the order `AccessibilityOptionsScreen`
  adds them, filled left then right per row at `y = 37` with a 25 px pitch
  (Narrator, Controls..., Closed Captions, High Contrast, Menu Background
  Blur, Text Background Opacity, Text Background, Chat Text Opacity, Line
  Spacing, Chat Delay, Notification Time, View Bobbing, Distortion Effects,
  FOV Effects, Darkness Pulsing, Damage Tilt, Glint Speed, Glint Strength,
  Hide Sky Flashes, Monochrome Logo, Panorama Scroll Speed, Hide Splash Texts,
  Narrator Hotkey, Rotate with Minecarts, High Contrast Block Outlines). The
  title sits at `y = 12`, the header separator at 31, and the
  Accessibility Guide | Done pair is 150x20 at `height - 26`. Closed Captions,
  High Contrast, Menu Background Blur (vanilla's 0..=10 steps, printed as
  `OFF`, `1` .. `10`), Chat Delay (0.0-6.0 s in 0.1 s steps), Notification
  Time (0.5x-10.0x in 0.1x steps) and Panorama Scroll Speed (0..1 in 1 %
  steps) are live and saved immediately; the rest draw vanilla's
  values and log their translation key when used. Narrator and Rotate with
  Minecarts are visibly grayed out (the renderer has no narration backend and
  no world), so they are also skipped by Tab.
* GUI Scale stores the user's preference unchanged. The effective scale is
  clamped to the window size when the UI is built, so a tiling window manager
  that has not resized the window yet cannot quietly rewrite 3 back to 2.
* The native window cursor follows the hovered control: horizontal resize on
  sliders (including while dragging), and the pointer hand on buttons, cycles,
  tabs, title buttons and language rows. Empty menu space uses the default
  arrow. Buttons keep the white hover outline while they are focused/recently
  used, not just while the pointer is over them; section tabs (26.3
  `MenuTabButton`) only brighten their outline while the pointer is actually
  over them. The hovered control and the last-used control may both highlight,
  but only one widget is ever the last-used one. Sliders use vanilla's dedicated
  `gui/sprites/widget/slider` groove: the dark groove never highlights, only its
  8x20 `slider_handle` does (its `_highlighted` art while hovered), and dragging
  maps the cursor to the handle's centre. The groove is nine-sliced with the
  sprite's own 1 px border; the handle is drawn whole, which keeps both bevels
  at 8 px wide. Button and slider labels are centred;
  when the text is wider than the widget it scrolls at a steady speed and
  rests for a second at each end, instead of vanilla's `sin(pi/2 * cos(...))`
  ease that races through the middle and crawls at the ends. The traversal
  time per pixel of overflow is that ease's average, so a label still takes
  the same time to cross, only at a constant speed. The label is clipped to
  its 2 px inset, not to the whole widget, so it is cut at the same edge
  vanilla uses instead of reaching the sprite's border.
* Hovering a control that 26.3 gives a tooltip (the Accessibility rows, Music
  & Sounds' captions, directional audio, frequency and toast rows, the Video
  Settings backend cycle, the title screen's friends/language/accessibility
  icon buttons, and Create New World's game mode, locked difficulty and
  commands rows) draws the game's own `tooltip/background` and
  `tooltip/frame` nine-slices: `TooltipRenderUtil`'s 3 px padding inside the
  9 px border, 10 px per line and a 12 px cursor offset. The content height
  starts at -2 like `GuiGraphicsExtractor.tooltip`, so the box is two pixels
  shorter than the sum of its lines. Placement follows
  `MenuTooltipPositioner`, so the box hangs just below the hovered widget and
  flips above it near the bottom of the screen. Text is word-wrapped at
  `Tooltip.splitTooltip`'s 170 px, and the finished box is then shifted until
  it lies fully inside the GUI; vanilla's own positioner only keeps the text
  origin in range, which let a tooltip near the top or left edge hang off it.
  The strings are the language files' `<option key>.tooltip` entries, resolved
  through the applied pack stack like every other resource, so a pack can add a
  tooltip to any row or retranslate an existing one, and a row no language file
  translates shows none instead of its raw key.
* Keyboard traversal uses `Tab` / `Shift+Tab`; arrows never move focus.
  `Enter` / `Space` activate the highlighted control, or the first control on
  the screen when nothing has been used yet. When the last-used widget is a
  slider, `Left` / `Right` step it by its displayed unit (1 degree of FOV,
  10 fps, 1% blur, one panorama-speed step, or 0.1x notification time) and
  save Options/Accessibility values immediately. Clicking empty space keeps
  the last-used highlight, and the title screen follows the same rules.
* Frame cap and VSync apply when the page is applied; VSync uses
  `swapInterval` on OpenGL and the wgpu present mode elsewhere.
* `Graphics` cycles through the backends offered on this platform (Auto,
  the platform's native wgpu backends, each OpenGL generation, and Software).
  Applying a different backend rebuilds the renderer **in place**: the old
  context is released first (its surface is detached and a wgpu device is
  destroyed explicitly; two contexts cannot share one window), the new
  backend is created on the same window, and the process, its window and
  everything it holds keep running. On macOS the release also resets the
  view's layer: `raw-window-metal` installs a `CAMetalLayer` on the view and
  wgpu leaves it there, and a layer-hosting view neither shows an OpenGL
  context's presents nor completes its `flushBuffer` - repeated Metal/OpenGL
  switching froze the window that way. Only a changed Graphics choice does this;
  the other video settings are applied without touching the renderer. Nothing
  is relaunched, so a shell running the game keeps its job, its log and any
  live connections. macOS swaps contexts on the live window too: the main
  thread is busy while the old context is released and the new one is built,
  but the window stays open, so the page and its settings survive the change.
  If the new backend cannot start, the previous one is recreated so the window
  keeps drawing and the Video Settings page stays open; only when macOS ends up
  with no renderer at all does it re-exec the binary as the last resort. A
  backend that fails at launch is added to `disabledBackends` and disappears
  from the cycle, so a broken driver cannot lock the renderer out.
* `--backend` pins a backend for one run (shown in Video Settings but not
  written to `options.txt` until the page is applied).
* Frame limiting uses the same 120/260 semantics as vanilla (260 = no limiter).
  The next deadline is kept on a fixed schedule and advanced by exactly one
  frame budget, rather than being reset from the actual start of the previous
  frame. If a timer wake is delayed, the already-due frame is drawn
  immediately and the schedule catches up instead of permanently reducing
  the sustained rate. Measured with VSync off on Vulkan: 60 cap = 60.0 fps,
  120 cap = 120.0 fps, 240 cap = 239.8 fps, unlimited = 292 fps (OpenGL 180);
  the remaining loss against the cap is the present work itself, which the
  frame timer then makes up. Frames can arrive in short bursts after a delayed
  wake, because the lost intervals are recovered. With the limiter off, the
  event loop draws directly instead of going through a redraw-event round
  trip. With VSync on the present paces the loop instead: the loop draws from
  the event loop directly and each frame's present does not return until the
  display has taken it (OpenGL blocks in the swap; the wgpu backend waits for
  its present thread to finish the blit), so exactly one frame is drawn per
  refresh and none is left queued to arrive together with the next one. The
  rate is the display's refresh rate and a cap above it cannot be reached -
  that is what VSync means on every backend. The frame cap is ignored while
  VSync is on, so turning VSync on with a low cap still runs at the display's
  rate instead of the cap.
* Presentation is decoupled from drawing while VSync is off. The OpenGL backend
  draws into the back buffer without swapping and the wgpu backends blit into a
  drawable only in `present`, so all of a frame's drawing work, its uploads and
  its command submission can finish before the surface is touched. (With VSync
  on, `present` waits for the frame, because there the display is the clock.)
  Measured at 854x480 with VSync off: the
  title screen went from 400 fps with p95 11.7 ms to 1900-2170 fps with
  p50 0.04 ms and p95 0.2-0.4 ms once the swap moved out of the frame; the
  remaining p99 spike is the display's ~60 Hz presentation, about 1 % of
  frames. The frame itself is cheap (0.04 ms): a loop that never presents
  measured 4790 fps.
* The software backend presents on its own thread. `softbuffer`'s
  `Buffer::present` blocks until the display server (and the compositor behind
  it) releases the frame, so pushing from the frame loop made the loop wait
  for the display on every frame. Finished pixels are now handed to a
  `present` worker that owns the surface (macOS builds it on the main thread
  before that worker starts, because softbuffer's Core Graphics backend can
  only take the window's `NSView` there, then hands it over); three buffers
  rotate between the rasteriser, a waiting slot and the display server, and a
  buffer is only handed back after `present` released it, so the compositor
  never reads memory the loop is writing. The frame is in physical pixels and
  macOS maps it through the view layer's `contentsScale`, so that scale is set
  to the window's backing scale before the Core Graphics surface is built;
  otherwise a Retina window draws the frame at double size with three quarters
  of it outside the window. Frames coalesce in the waiting slot: a newer
  frame replaces a queued one whose buffer is recycled immediately, so the
  loop is never made to wait for frames nobody will see. Measured at
  1642x1788 (GUI 547x596) on the title screen, VSync on, cap 120: 65.5 ms per
  frame (15.3 fps, p95 68.2) before, 51-52 ms mean / 50 ms p50 (19.3 fps, p95
  66.5) after, with the handoff measured at 0.01 ms and `present` at 2.06 ms on
  the worker. The three rotating frame buffers cost ~35 MB at that size.
* The software rasteriser fills a triangle with incremental edge functions:
  each row evaluates `w0..w2` once and then only adds a constant x step, the
  barycentric normalisation is folded into the UV and tint interpolants up
  front, and the canvas bounds are part of the clip so the inner loop indexes
  the frame buffer without a per-pixel bounds check. `Texture::sample_uv`, the
  hottest call in the CPU backdrop, now unpacks the four texels directly and
  skips the alpha channel. The output is unchanged (a full frame differs from
  the previous rasteriser by at most 2 levels per channel, from reassociated
  float arithmetic), while the GUI quads went from 10.7 ms to 6.4 ms and the
  panorama from 46 ms to 31 ms per frame at 1642x1788.
* The OpenGL backend reads the framebuffer back only for the `--capture`
  frame. It used to call `glReadPixels` and convert every pixel on the CPU
  every frame, which stalled the GPU pipeline: at 1642x1788 GL2 measured about
  15 ms per frame before and 1.21 ms after (GL1 1.08 ms, Vulkan 1.10 ms).
  The generic `gl` fallback also tries GLES 2.0 before desktop 1.2 now,
  because drivers that reject desktop 2.1 can still expose GLES 3.x; taking
  1.2 first silently dropped that backend into fixed function.
* All 145 locale files from the 26.3 asset index (plus the jar's `en_us`) are
  listed, and resolve with an `en_us` fallback and support `%s`, `%1$s` and
  `%%`. Selecting a language retranslates every screen immediately. Names and
  regions come from the pack's `pack.mcmeta` `language` section like 26.3's
  `LanguageMetadataSection`, so `en_us` reads "English (US)" instead of the
  legacy "United States" string its language file still carries; only `en_us`
  and the selected locale are *parsed*, so the other 143 files are never
  opened at startup. Parsing all of them eagerly cost ~180 MB of the process's
  resident memory. The screen itself follows 26.3's `LanguageSelectScreen`: the
  search hint is grey italics, the selected row has a white border while the
  list is focused and a grey one once the search box or a button takes the
  focus, the accuracy warning is centred the way the footer's `FrameLayout`
  centres it, and the scrollbar is the 6 px `widget/scroller_background` and
  `widget/scroller` nine-slices rather than flat squares. The wheel moves
  `scrollRate()` - half an 18 px entry - per notch instead of jumping rows, and
  the scroll amount is a double: pressing the track starts `AbstractScrollArea`'s
  thumb drag, so dragging moves the list texture pixel by texture pixel and
  the thumb position truncates the same way `scrollBarY` does.
* Text uses the vanilla font providers with per-glyph advances: the bitmap
  sheets (`ascii.png`, `accented.png`, `nonlatin_european.png`) for
  Latin-1, Greek, Cyrillic and Hebrew, plus 26.3's `unihex` providers over the
  index's GNU Unifont archives (`font/unifont.zip`, 114 432 code points). A
  unifont glyph is rasterised into a 1-bit texture the first time it is drawn
  and sampled at half size, so CJK, Hangul, Arabic, Thai and Devanagari labels
  render with the same spacing as vanilla instead of falling back to the
  locale code. Text gets 26.3's full text pipeline: `ArabicShaping` joins the
  letters into the U+FE70..U+FEFF presentation forms (lam-alef collapses into
  one ligature), then `FormattedBidiReorder`'s bidi rules (W1-W7, N0-N2) put
  each string into visual order. The first strong character picks the base
  direction, right-to-left runs reverse character by character with their
  brackets and quotes mirrored, and Latin or number runs keep their own
  order, so an Arabic name reads correctly on an English screen and English
  names stay left to right on an Arabic one.

Resident memory on the reference machine at 845x480 with the Options screen
open: **145 MB with blur at 0 %** and **191-198 MB at 50 %** (sampled from
`/proc/<pid>/status`). The difference is the sharp panorama faces plus the two
baked blur levels; a `BlurKey` change now drops the previous chain before the
worker allocates the next one, and the 32 MB equirect the blur is built through
is handed back with `malloc_trim` as soon as the result is swapped in, so the
build-time high-water mark no longer sticks. The disk blur cache went from
1.5 GB to 121 MB, and a capture run (60 frames) takes 481-512 ms instead of
549-599 ms because startup no longer decodes the unused panorama sets.
The blur cache also kept `blur-*.tmp-*` files from a killed run forever
(one was 11 MB); `prune_cache` now removes a temporary whose writing process
is gone, or, off Linux, one that is over an hour old.
Remaining bulk is the driver: the same frame costs ~137 MB on the software
backend, and llvmpipe adds roughly 60-100 MB of texture, tile and JIT memory
that the process cannot hand back.

`--screen options|video|language|accessibility|resourcepack|singleplayer|multiplayer|createworld`
opens a screen on startup, which is what the window-capture tests use.

### Textures and resource packs

No texture is baked into the binary or referenced by a hard-coded path. Every
one is resolved through `TextureManager` against a pack stack: the built-in
`assets/minecraft` pack first, then each applied pack from lowest to highest
priority, so the last applied pack wins. `Assets` only holds the resolved
handles (`widgets`, `slider`, `logo`, the font sheets, the panorama faces, ...)
and refreshes them with `reload_textures()` after the stack changes.

* Lookups are cached in a path -> `Arc<Texture>` map, misses included, and are
  dropped only when the stack changes. A hit is one read lock and one hash
  lookup. The same `Arc` is returned every time, which keeps the GPU backends'
  texture caches warm, so a menu frame never re-uploads or re-decodes
  anything. Those caches key on `Texture::id`, a process-wide counter, never on
  the `Arc` address: a reload frees the old textures and the allocator hands
  the next decode the freed address, and a pointer-keyed cache would draw that
  texture with the previous one's upload. The panorama chain keys its uploads
the same way, from the ids of its six (and half-blur) faces.
* Startup and every pack change decode the 9 GUI textures, the 6 panorama
  faces and the font sheets **concurrently** across the available cores
  (`TextureManager::preload` plus per-set face loading), so the reload is one
  short parallel burst instead of ~20 sequential PNG decodes.
* Zips keep their central directory open in the pack (one archive read at
  install time); a resource read is one hash lookup plus one inflate, and each
  texture is read once per stack. Folder packs read straight from disk.
* Screens never look up a texture per frame: they draw from the `Arc` handles
  they were built with, and rows draw borrowed `&str`/`Cow` names.
* A pack may override any texture, including the font sheets and the six
  panorama faces (set names are discovered from the built-in pack's folder
  layout). A corrupt override is reported and skipped, so it cannot hide the
  pack below it.
* Panorama faces are decoded on first use, not at startup: only the set being
  drawn is resident (6 x 1024 px faces, ~24 MB), instead of every installed
  version's set (~24 MB each). The frame loop keeps the decoded
  `Arc<PanoramaFaces>` for the current set in `App`, so drawing does not lock
  the asset cache or clone a name string per frame. A reload drops the cache
  so a pack's override takes effect on the next frame.

A resource reload swaps every texture for a freshly decoded one, so the app
never releases an upload while its `Texture` is still alive and drops the ones
that died (`Renderer::purge_textures`). Every backend cache entry keeps a
`Weak<Texture>`, so a reload only re-uploads the art the stack actually
replaced: toggling a UI pack leaves the panorama faces and the 30 MB blur chain
uploaded, instead of deleting and rebuilding ~54 MB. The purge runs again about
a second later (the frame that replaced the textures still referenced them) and
`malloc_trim` then hands the freed heap back to the OS, so resident memory
returns to its baseline instead of staying at the reload peak.

Pack toggles also no longer re-decode the title panorama: the faces are
invalidated only when the set of packs that *provide* them changes
(`panorama_0.png`), so toggling High Contrast, Programmer Art or any UI pack
while a panorama pack is applied keeps the cubemap and stops the blur from
being regenerated.

The application state of the packs is stored in the vanilla key:
`resourcePacks:["vanilla","file/Fresh.zip"]`. Stored packs live in
`resourcepacks/` beside `options.txt`. Two packs are built in and always
listed: **High Contrast** (`high_contrast`) and **Programmer Art**
(`programmer_art`). They are not in the client jar: Minecraft ships them as
zips in the asset index (`minecraft/resourcepacks/*.zip`), which the
first-launch downloader unpacks to `assets/high_contrast/` and
`assets/programmer_art/` with their own `pack.mcmeta`, real `pack.png` icon and
`assets/minecraft/...` tree. That makes them real packs: applying one overrides
the GUI sheets, separators and sliders like any other pack, and they are
written to `options.txt` by id instead of `file/...`. Accessibility's
`High Contrast` button is bound to that pack: toggling it applies or removes
`high_contrast`, and applying the pack in Resource Packs flips the setting.

A pack that brings its own UI art also replaces the menu backdrop. Modern packs
ship `gui/menu_background.png`, which is drawn over the panorama (or its blur)
32 px per tile and blitted exactly as the file is, like 1.20.5+ does: High
Contrast's is opaque black, so its menus and option sections are pure black,
Programmer Art's is already the darkened dirt, so it is not dimmed a second
time, and the game's own is a translucent wash over the blurred panorama, so
it darkens the view instead of hiding it. Packs from before 1.20.5 ship
the widget sprite and/or `gui/options_background.png` instead and get the
tiled `options_background.png` multiplied by 0.25, exactly like
`Screen.renderDirtBackground`, so they keep the classic dirt. A
panorama-only pack (like a title-screen pack) keeps the panorama. Screens
always draw the panorama and then the resolved `Assets::backdrop` on top, so
the switch happens in the same reload as the rest of the pack's textures and
no translucent art can ever black out a screen.

`Resource Packs...` is 26.3's `PackSelectionScreen`: a 49 px header with the
`resourcePack.title` centred at `y = 4`, the "Drag and drop files into this
window to add packs" hint at `y = 17` and a 200x15 search field at
`(width/2 - 100, 30)`; two 200 px lists at `width/2 - 215` and `width/2 + 15`
running from `y = 49` to `height - 33`, each opening with a centred bold,
underlined `Available` / `Selected` header at `y = 53`; and `Open Pack Folder` /
`Done` 150x20 at `height - 27`. Rows are 196 px wide, contain 2 px of
padding, and start at `y = 64`: rows draw the
whole `pack.png` (or `misc/unknown_pack.png`) in the 32 px icon cell at
content `+2`, the name at `+34/+1`, truncated to 157 px with an ellipsis, and
the description word-wrapped into the
two lines below it (`Font::wrap`, vanilla's `Font.split`, with ` (built-in)`
appended for the game's own packs, which is `PackSource.BUILTIN`'s decoration),
vanilla's red `0xFF770000` bar for a pack without readable `pack.mcmeta`, and
the `gui/sprites/transferable_list` arrows over a hovered icon, one 32x32 cell
per action like vanilla's `PackEntry`: select on the right half of an
available pack, remove on the left half of an applied one, and move up/down on
its top/bottom right quarters (each cell has a `_highlighted` twin). Both move
arrows are always drawn and the one the stack does not allow is dimmed,
instead of disappearing. The scrollbar only appears when a list overflows.

Modern versions draw this screen over the panorama like every other menu, so
the backdrop is the (optionally blurred) panorama and each list only darkens
its own rect (a 55 % black quad) instead of tiling dirt over it — unless an
applied pack asks for the classic tiled background (see above). The list
titles are bold and underlined, pack rows show the pack's `pack.png` (built-ins
read `assets/<id>/pack.png`, the vanilla pack `assets/minecraft/pack.png`).
The selected list is one stack that includes the built-in **Default** pack in
its place, exactly like vanilla's `options.txt` (`resourcePacks:["vanilla",
...]`): the default pack cannot be removed, but it can be moved up and back
down like any other row, which is how packs end up *below* it. No other pack
may cross it, so a pack directly above Default cannot be moved past it.

Dragging `.zip` files (or pack folders) onto the window installs them: they are
copied into `resourcepacks/` under a non-clobbering name (`Pack (2).zip`) and
the lists refresh. Clicking an available pack applies it at the top of the
stack, clicking the left half of an applied pack's icon removes it, and its
top/bottom right quarters move it up or down. Changes are applied and saved
immediately, as in vanilla's resource reload.

On the first launch (`options.txt` does not exist yet) every pack already
installed in `resourcepacks/` applies itself, in name order, and the stack is
written out before the title screen's first texture resolves. That is once per
fresh install: later starts follow `options.txt`, so a pack the player turns off
stays off, and `--screen options|resourcepack` shows the same stack. The two
built-in packs are offered rather than installed, so they are never applied on
their own.

### Shared geometry

Every backend consumes `gfx::mesh::Mesh`, built once from the draw list. It
holds interleaved vertices (position, UV, tint), texture/filter batches and the
panorama request, so quads, tinting, nine-slices and the software rasteriser
are not reimplemented per API. Shader bodies are written once and prefixed with
a version header (`#version 120`, `130`, `330 core`, ES `100`/`300`), so GLSL
changes do not have to be repeated per dialect.

### Panorama

The path matches vanilla `CubeMap`: an 85° perspective view of six textured
quads on a ±1 cube, rotated by `Rx(190°) · Ry(-yaw)` in four jittered passes.
Programmable backends intersect the view ray with that cube per pixel using the
decompiled face/UV table; the six faces are packed into one atlas (array
texture on wgpu) so all backends sample the same texels. The fixed-function
path draws the same six quads with the real GL matrix stack and a depth buffer,
so it stays on the GPU and uses the identical transform chain.

All OpenGL textures are padded to power-of-two sizes (required by GL 1.x) and
quad UVs are remapped to the used region, so padded and unpadded paths sample
the same texels. Quad UVs wrap (`REPEAT`) rather than clamp on every backend,
which is what vanilla's texture state does and what lets a tiled background
sample past `u`/`v = 1` in a single quad.

Menu screens, Resource Packs included, reuse the same panorama as their
backdrop. Rather than a
screen-space post-process, the app blurs the cubemap once on a worker thread,
then hands the two blur levels to the GPU panorama pass. Rotation therefore
costs exactly the same as the sharp title panorama (one set of six quads);
there is no downscaled backdrop and no per-frame CPU work. The base blur is
**angularly uniform**: the six faces are resampled into a 4096x2048
equirectangular image (11.4 pixels per degree, the same density as a 1024 px
face), blurred there with three box passes and horizontal wrap, and converted
back to six full-resolution faces. Rows are evenly spaced in latitude but not
in longitude, so the horizontal window widens towards the poles by
`1 / cos(latitude)` and the blur radius stays constant in degrees instead of
growing weaker along near-horizontal detail the further up the view it sits.
Rows, pass bands and faces are spread across up to eight cores, so a full-size blur takes well under a second instead of
blocking a frame. Sampling the whole cube for every equirect
texel is the perspective-correct equivalent of placing the four neighbouring
faces around the first one and stretching their outer edges by two, so the
45-degree cube edges meet without breaking: adjacent faces collect the same
neighbour pixels. The outer face row/column is pinned to the exact 45-degree
boundary and the converted face samples the equirect map with horizontal wrap,
so both sides of every seam (including the `u = 0`/`u = 1` seam that runs down
the centre of the back face) touch with the same blurred pixels. Blurring the
faces directly made the centre of each face much softer than its edges, because
cube texels cover a smaller solid angle at the centre; the equirectangular pass
keeps the radius constant in degrees. The filter extent is a solid angle, not a texel or
screen-pixel footprint (angular extent filtering, as described for cube maps by
Isidoro, *Cube Map Filtering*, SIGGRAPH 2005, and as used by spherical blur
tools such as Nuke's EnvironmentBlur). A perspective view is not uniform in
angle, though: a pixel at the edge of the window spans only
`1 / sqrt(1 + r^2)` as much arc as one at the centre, so a single angular
radius looks up to 2.1 times as strong in the corners of an 85 degree view.
Vanilla blurs the rendered frame, so its backdrop is equally soft everywhere,
but a full-screen blur pass every frame is far too expensive for a menu.
Instead the bake produces a two-level chain - the full blur and half of it,
the latter at the source face width - and the panorama shaders mix the two per
pixel with the closed form in `background::half_blur_weight`. That is a
prefiltered environment map sampled with a per-pixel filter size (Kautz,
Vazquez, Heidrich and Seidel, *Pre-Filtered Environment Maps*, 2002), the same
scheme renderers use for glossy reflections: one extra texture fetch per
sample, no extra pass and no per-frame CPU work, with the blur constant in
screen pixels. The GL 1.x fixed-function fallback can only bind one texture
and keeps the full-blur level. The blur runs whenever the
blur amount or the window size changes (the panorama projection is always
vanilla's 85 degrees, so the FOV option cannot affect it); until it finishes
the menus show the sharp panorama, then switch to the blurred cubemap. Results
are cached in memory by (source hash, window size, blur) — one chain at a
time, since each is ~30 MB and anything else is a disk read away — and written
atomically to `blur-cache/` beside `options.txt`, so a screen reopens instantly
and the next launch loads the cached faces. The folder is pruned to the four
newest files (`background::prune_cache`) at startup and after each write: one
file is 30 MB per window size and blur level, so ordinary resizing had grown
it to 1.5 GB. Work is deferred briefly after a resize so the
window manager's provisional startup size cannot trigger a wasted 30 MB blur. Rendering only uses a blur chain whose key matches the current
settings; a cache miss falls back to the sharp panorama rather than showing a
stale blur. At 0-2% the sharp cubemap is used directly and no precompute is
scheduled.

## Accounts and the MCRender page

Options ends with `MCRender...`, beside Credits & Attribution. It is a tabbed
sub-screen in the same style as Video Settings: the `Accounts` and `Assets`
tabs are the same `MenuTabBar` at the top of the screen that Create New World
uses, with no separate page title.

- **Accounts** is a list built like the resource pack list: 36 px rows with a
  32 px icon, the account name and kind, a green marker on the one a launch
  would use, and a `Delete` button per row. The icon is the Microsoft logo for
  an account that signs in with Microsoft, and the same logo greyed out with a
  red line through it for an offline account. Hovering it shows the three
  overlay buttons in the pack screen's exact layout: the same 32 px
  `transferable_list` cells blitted over the same icon pixels with the same
  16 px split, except that the main arrow is the `select` cell (the arrow that
  points into the list) where an applied pack row shows `unselect`. The left
  half plays that account, the right half moves it up or
  down the list. Play on a Microsoft account renews both its tokens from the
  stored Microsoft refresh token, with a panel that says what it is doing and
  an activity bar until the new session is in; the device-code sign-in is only
  the fallback for an account stored without a refresh token. An offline
  account is activated immediately. `Add Account` opens the same offline-or-Microsoft chooser the
  first launch shows. Offline accounts hold no token and never contact
  Microsoft. Adding a Microsoft account starts the device-code flow: the page shows the
  `microsoft.com/link` URL and the code, `Open Browser` launches the default
  browser, and a worker thread polls Microsoft until the sign-in completes or
  fails. A failure replaces the waiting text with the reason. Expired sessions
  are also renewed in the background the first time the page is opened in a
  session.
- **Assets** reports whether the Mojang asset tree is complete and re-downloads
  it with an inline progress bar.

Sign-in uses `minecraft-msa-auth` for the Xbox Live / XSTS / Minecraft token
exchange and the OAuth device-code flow for the Microsoft token. The account
list is written to `mcrender-accounts.dat` beside `options.txt`, sealed with
AES-256-GCM under a key derived from this machine's identifier; unlike
vanilla's plain-text launcher file, copying it to another machine does not
hand over working tokens. Offline accounts use the same store, with no secrets
in them. The world menus (`Singleplayer`, `Play Multiplayer` and `Create New
World`) are drawn, but the game cannot save a level or join a server yet, so
accounts are managed and refreshed but not otherwise used by a launch.

Microsoft's sign-in page names the application behind the client id, and the
shared public Minecraft client id this build falls back to belongs to Prism
Launcher, so the page says "Prism Launcher". Only an Azure application of your
own changes that: register one (public client, device-code flow allowed) and
set `MCRENDER_MSA_CLIENT_ID` to its application id. The sign-in panel only
states the name, so the game does not tell players about environment
variables.

## Accuracy

- Assets are downloaded from Mojang's public servers on first launch (the
  current release's client jar and asset index, plus the menu chrome and
  panorama sets it no longer ships), never copied from a local game
  installation. No screenshots are used as source data.
- Layout, GUI scaling, nine-slice buttons, splash transform, logo blur and font
  advances follow the decompiled 26.3 screens: the title screen draws 26.3's
  layout (three 20x20 icon buttons at
  `j + 72` — friends, language, accessibility — and Options/Quit at `j + 96`,
  instead of 1.20.1's two icons beside Options/Quit at `j + 84`). The three
  icon sprites are read from the 26.3 jar with the other modern chrome.
- Select World and Play Multiplayer take their fixed chrome from the 26.3
  client (`javap -c` on the cached jar): Play Multiplayer's title at `y = 12`
  and its list from `y = 33` to `height - 60` (`HeaderAndFooterLayout(33, 60)`),
  Select World's title at `y = 10`, the 200x20 search field at
  `(width/2 - 100, 22)`, its list from `y = 48` to `height - 64` (36 px rows,
  13 px header), the six
  Select World buttons (150 px wide at `height - 52`, 72 px wide at
  `height - 28`) and the two 308 px multiplayer footer rows with their 100
  px and 74 px buttons. The game places the multiplayer rows and the Create
  New World tab bodies with its layout engine, which this renderer does not
  have, so those two offsets follow the world screen's 20 px rows. The Select
  World search field is empty: `SelectWorldScreen` passes `selectWorld.search`
  as the edit box's narration label, and only `setHint` draws grey placeholder
  text, which the screen never calls. The menu is branded
  `Minecraft: Rust Edition Alpha <project version>` with a project copyright
  line, so the bottom text intentionally differs from vanilla.
- Verified numerically on this machine with frozen time and `--splash 0` (the
  splash line is otherwise chosen at random per process) and comparing pixels:
  - 854x480, Vulkan vs software: mean absolute error 0.046/255, no pixels
    differ by more than 32.
  - 1642x1788, GLES 3.0 (GLSL ES 300) vs software: mean 0.023/255, 0.0001% of
    pixels above 32.
  - 1642x1788, fixed-function vs software: mean 4.1/255, 2.4% of pixels above
    32 (fixed-function filtering and 8-bit blending per panorama pass). The
    fixed-function panorama applies the menu brightness in the source colour
    and draws its six faces without a depth test; folding the brightness into
    each pass's alpha made the four passes converge to
    `1 - (1 - weight * alpha)^4`, and
    depth-testing the jittered passes rejected fragments face by face, which
    dimmed the cube unevenly.
  - 3840x2160, Vulkan vs software: mean 0.739/255, 0.025% of pixels above 32.
- `--debug` draws the FPS, average frame time and a rolling frame-time chart in
  the top-left corner, and resident memory with its own chart in the top-right,
  through the same draw list, so it is covered by every backend and appears in
  `--capture` frames. Both charts give every sample its own 1 px column, so a
  bar never alternates between two frames or skips every other sample. The
  frame chart is green/amber/red; the memory chart uses a separate teal → blue
  → violet ramp tinted by each bar's height, so the panels never read as the
  same metric. Memory is read from `/proc/self/status` once a second (the panel
  is skipped where that is unavailable) and the chart scales to the session's
  peak. The overlay also has a `Debug` toggle in Video Settings → General and
  the choice is stored as `debug` in `options.txt`.

## Sounds

The menu plays vanilla's own sounds, fetched from the asset index like the
textures. Nothing is decoded up front and nothing is decoded on the UI thread:

- **Streaming decode.** Every voice owns a `lewton` Ogg Vorbis reader and the
  mixer pulls one packet at a time, keeping ~85 ms decoded ahead. A
  three-minute menu track costs a few kilobytes of samples instead of ~30 MB,
  and a button click is audible within one 512-frame block (~11 ms).
- **One mixed stream.** Voices are resampled to 48 kHz with linear
  interpolation (pitch is the rate ratio), scaled by their `sounds.json`
  volume, their category and Master, summed and clamped once to 16-bit. Every
  device receives the same stream, so the sound is identical on all of them.
- **Device chain.** OpenAL is opened through `libloading` (`libopenal.so.1`,
  `OpenAL32.dll`, `OpenAL.framework/OpenAL`), preferring a 48 kHz context; if
  the library or a device is missing the engine falls back to ALSA
  (`libasound.so.2`, `default` → `sysdefault` → `plughw:0`) and finally to a
     silent device that paces the mixer like a real one. A device that dies
   mid-session is replaced by the silent one instead of stopping the app, and
   the mixer keeps reopening it in the background, so a laptop resumed from
   suspend or a headset plugged back in plays again instead of staying silent.
   OpenAL Soft's `ALC_CONNECTED` is checked when the implementation reports it
   (an implementation without the query is never treated as disconnected), and
   a source whose queue stops moving is a loss too.
- **OpenAL install.** A machine with no OpenAL at all gets OpenAL Soft
  downloaded once into `openal/` beside `options.txt`, and the loader uses
  that copy before a device is opened; a system copy always wins when it
  exists, so a distribution package is never duplicated. Linux takes Debian's
  `libopenal1` (OpenAL Soft's own binaries ship only Windows DLLs), unpacked
  without root by whichever archiver is present (`dpkg-deb`, `bsdtar`, or
  `ar` + `tar`); Windows takes `soft_oal.dll` out of the official OpenAL Soft
  zip. macOS downloads nothing (it always ships `OpenAL.framework`), and
  neither does a `--screenshot`/`--capture` run or an explicit
  `--sound alsa|null`.
- **PipeWire.** Distributions sometimes install PipeWire's client library
  without the daemon. With no `pipewire-0` socket in the session, OpenAL
  Soft's PipeWire driver cannot read `client.conf` and logs a wall of
  `[W][pw.conf]`/`[ALSOFT]` lines before falling back to ALSA. The renderer
  then writes a minimal `openal/alsoft.conf` (`drivers = pulse,alsa`) and
  points `ALSOFT_CONF` at it for its own process, so a session with a
  `pipewire-pulse` or PulseAudio server keeps it and one with neither goes
  straight to ALSA. A running PipeWire server, and a user's own
  `ALSOFT_CONF`, are left alone.
- **Categories.** All eleven `SoundSource`s exist with vanilla's names and
  `options.txt` keys (`soundCategory_master` … `soundCategory_ui`), and the
  sounds registry is `sounds.json` from the applied pack stack, so a resource
  pack can replace any event or sound file.
- **Music & Sounds.** The page mirrors 26.3's `SoundOptionsScreen`: the title
  centred in the 33 px header at `y = 12`, a full-width (310x20) Master Volume
  row at `y = 37`, the ten categories two
  per 25 px row (Music | Jukebox/Note Blocks, Weather | Blocks, Hostile Mobs |
  Friendly Mobs, Players | Ambient/Environment, Narrator/Voice | UI), a
  full-width Device cycle, then Closed Captions | Directional Audio and
  Music Frequency | Music Toast. Volume labels are
  `options.percent_value` ("Music: 100%"), 0 is vanilla's "OFF"; the
  toggle reads "Closed Captions: OFF", cycles "Music Frequency: Default".
  Every label resolves through the language keys: the downloaded 26.3
  `en_us` supplies the English strings (nothing is compiled in, so a pack can
  retranslate them too) and a selected locale always wins. Sliders apply
  immediately and save on release; toggles and cycles apply and save on
  click. The Device row cycles "" (System Default) and the devices the
  backend lists, then reopens the output; a device that cannot be opened
  falls back to the silent device rather than stopping the app.
  Like `OptionsList`, the page scrolls half a row per wheel notch and clips
  its rows above the footer, so at the default 854x480 window (427x240 GUI
  pixels) the two lowest rows scroll into view instead of hiding under
  `Done`.
- **UI sounds.** A press on a button, tab, cycle or a language/pack/account
  row plays `ui.button.click` (`random/click_stereo` in 1.20.1) at
  `SimpleSoundInstance.forUI`'s 0.25 volume in `MASTER`. Enter/Space on a
  focused widget plays it too; empty clicks, Escape and Tab traversal do not.
- **Menu music.** The title screen plays `music.menu` at each entry's own
  volume (`music/menu/menu1` … `menu4`, 0.4 on the game tracks), one random
  track after another with a 1 s gap, weighted like `sounds.json` does. Every
  screen here is a menu, so it keeps playing through Options and the other
  pages. `MusicManager`'s fade is reproduced: muting Master or Music fades the
  track down at vanilla's 0.97 per tick and, once it is inaudible, stops it —
  the voice, its decoder and its read-ahead buffer are released, and only the
  track name and the second it reached stay. Raising the volume again seeks
  back to that second and fades the same song in instead of starting another.

The first launch fetches `sounds.json`, every numbered variant of the click
and the four `music/menu` tracks (~7 MB); the 51 MB of `music/game` tracks
that `music.menu` also lists are left out because this renderer has no world
to play them in. `--sound auto|openal|alsa|null` pins the device for one run,
and `--screenshot`/`--capture` stay silent and deterministic.

On this machine (no system OpenAL) the first start installs Debian's
`libopenal1` into `openal/` and the engine reports `OpenAL (OpenAL Community,
1.1 ALSOFT 1.24.2)`; ALSA (`default` → `sysdefault` → `plughw:0`) stays the
fallback when neither library opens. The click's own tests check that the
stream is audible at the 0.25 volume and no louder.

## Usage

```sh
cargo run --release                        # window, auto backend
cargo run --release -- --backend vulkan
cargo run --release -- --backend gl2
cargo run --release -- --backend gl1
cargo run --release -- --list-backends     # probe adapters
cargo run --release -- --sound alsa          # pin the sound device
cargo run --release -- --sound null          # no audio device at all

# Headless screenshot (software, wgpu backends):
cargo run --release -- --backend vulkan --screenshot out.png
cargo run --release -- --screenshot out.png --width 1920 --height 1080

# Window capture (needed for OpenGL, which has no offscreen path):
cargo run --release -- --backend gl2 --capture out.png

# FPS / frame-time overlay (also works with --capture):
cargo run --release -- --debug
cargo run --release -- --backend gl2 --capture out.png --debug
```

Other flags: `--debug` (FPS/frame-time overlay; also in Video Settings →
General), `--screen NAME` (options,
sound, video, language, accessibility, resourcepack, mcrender,
singleplayer, multiplayer or createworld), `--sound
NAME` (auto, openal, alsa or null), `--bench SECONDS`
(frame-time statistics), `--scale N` (GUI
scale, 0 = vanilla auto), `--time SECONDS`, `--splash INDEX`, `--cursor X,Y`,
`--assets DIR`, `--help`.

## Known limitations

- Direct3D 12 and Metal are implemented through wgpu but cannot be exercised on
  this Linux machine; they report "no adapter" instead of failing silently.
- This machine's virtual GPU exposes OpenGL 2.1 only, so `gl3`/`gl4` context
  creation fails here and those shader paths are untested. `gl3`/`gl4` report
  the driver error instead of falling back silently when requested explicitly.
- wgpu has no Direct3D 11 backend, so Windows machines limited to DX11 fall back
  to Vulkan/OpenGL/software rather than using DX11.
- The OpenGL backend is developed and tested on Linux (EGL/GLX). The Windows
  (WGL) and macOS (CGL) display setup is compiled but not exercised here.
- GLES 1.1 is selected automatically when a desktop GL 1.x context is not
  available, and shares the fixed-function code path, but this machine only
  exposes desktop GL 2.1, so that context request is untested at runtime.
- `--capture` is required for OpenGL screenshots; use `--screenshot` for the
  software and wgpu backends.
- The Options screen mirrors vanilla's entry grid, but only Music & Sounds,
  Video Settings, Language, Accessibility, Resource Packs and MCRender open a
  real screen. Chat Settings, Skin Customization, Controls and Credits &
  Attribution open a titled "not implemented" page. `Online...` does too.
- Select World and Play Multiplayer draw vanilla's titles, list sections and
  footer buttons but no rows: this renderer cannot read saved levels or a server
  list yet. Since no level list exists, Singleplayer takes vanilla's
  empty-list shortcut straight to Create New World, and Cancel there pops
  back to the title screen instead of an empty Select World;
  `--screen singleplayer` still opens the list page for captures. The
  search field is empty (its
  `selectWorld.search` string is only the edit box's narration label) and is
  not clickable, and the list-dependent buttons stay in
  vanilla's disabled sprite because nothing is selected. Create New World
  lays its tabs out with 26.3's `GridLayoutTab` (each grid aligned at one
  sixth of the body height, 8 px row spacing) and draws the labelled World
  Name and seed fields from `widget/text_field` /
  `widget/text_field_highlighted` with a blinking caret and the I-beam
  pointer. The labels sit flush with the left edge of their fields. Both
  fields are editable: click one (or Tab to it) and type; Backspace, Delete,
  Home, End and the arrow keys work, up to 32 characters. Hardcore shows Hard
  difficulty and OFF commands and disables both rows until another mode is
  picked. Creating a level is still not
  implemented: its button opens the "not implemented" page, while the
  Customize, Game Rules, Experiments and Data Packs buttons each open their
  own page. The seed box's
  label is `selectWorld.enterSeed`, and its empty value shows the
  `selectWorld.seedInfo` hint ("Leave blank for a random seed"). World Type
  and Customize share the first row; Generate Structures and Bonus Chest use
  26.3's `SwitchGrid` rows (label left, 44 px ON/OFF toggle right). Customize
  is enabled only while the world type has a preset editor (Superflat or
  Single Biome), as `WorldTab` does. The Superflat layer editor, the Single
  Biome picker, Game Rules, Experiments and Data Packs pages are reachable
  from the Create New World buttons (Done and Cancel return to the form), but
  their edits are not carried back into it yet. The Superflat Presets button
  opens `PresetFlatWorldScreen`: the nine built-in presets in the visible-tag
  order, 24 px rows holding the preset's `display` item in an 18 px
  `container/slot` frame, and `Use Preset` applying the chosen layers and biome
  to the editor. The export box uses vanilla's `height*block` form
  (`2*minecraft:dirt`). Both customisation lists use
  `AbstractSelectionList`'s 220 px centred rows inside the full-width list, and
  every list scrollbar is the `widget/scroller` pair placed eight pixels right
  of the rows and draggable like the Language list's, which on these pages
  means every list: presets, both customisation lists, Game Rules, Experiments
  and both data pack lists. The selected preset's
  border is white while the list has the focus and grey after a press on the
  export box, and the preset rows take no hover wash. Game Rules uses the same
  220 px rows, with the category headings centred, the ON/OFF cycles
  right-aligned 45 px inside them, and 26.3's whole `GameRules` registry: all
  59 rules (47 booleans, 12 integers) in `GameRuleCategory.SORT_ORDER` order
  and by registry id inside a category. Integer rules edit in a 44x20 box and
  paint their text red while it does not parse. Experiments lists the three
  feature datapacks the 26.3 client ships under a red warning, with vanilla's
  `SwitchGrid` row spacing, and the data pack page shows the built-in Default
  pack plus those three as available. Each row carries a 32 px icon (the jar's
  `pack.png` for Default, `textures/misc/unknown_pack` for the three feature
  packs, which ship none), the pack's own title, and `PackSource.decorate`'s
  `(built-in)` / `(feature)` suffix on the description rather than the name.
  Block icons in the layer, preset and data pack rows are `ItemRenderer`'s
  isometric cubes: the block's top sprite on the upper rhombus and its side
  sprite on the two faces below, with the flat lighting block items use. `HeaderAndFooterLayout`
  pages centre their 20 px footer row at `height - 26`. The world name defaults
  to 26.3's "New World", and the World Type cycle reads
  `generator.minecraft.normal` ("Default").
- No system OpenAL is installed on this machine, so the library actually
  loaded here is the one the first-launch install unpacked into `openal/`
  (Debian's `libopenal1`); the system-library lookup, Windows' `soft_oal.dll`
  and macOS' `OpenAL.framework` are compiled but not exercised. ALSA
  (`default`) and the silent device are the fallbacks.
- Only the menu's sounds are downloaded (`sounds.json`, the click and the
  `music/menu` tracks), so an event the menu never plays is skipped with a
  "missing" line instead of being fetched. The UI has no toasts, so
  `ui.toast.in/out` are not downloaded or played.
- The Music & Sounds page's Closed Captions and Directional Audio settings
  are
  stored but not applied yet: the renderer draws no subtitle lines and the
  mixer does not request an HRTF context. Music Frequency and Music Toast are
  saved only, because vanilla applies them while in a world and to the toast
  that a menu-only renderer has neither of. Device switching enumerates
  OpenAL's devices and tries ALSA's routes (`default`, `sysdefault`,
  `plughw:0`); the OpenAL list is the one in use here, and an ALSA route is
  shown by its route name.
  Some backends are platform specific; `--list-backends` prints what this
  machine can actually create. Vanilla's remaining video rows (graphics,
  render distance, ...) and the language screen's "Force Unicode Font" toggle
  are also not implemented.
- The bidi pass implements UAX #9's weak/neutral rules and paired brackets
  for single-line strings, but not explicit embedding/isolate controls (no
  translation file uses them), and the mirror table covers the common bracket
  and quote pairs rather than every `Bidi_Mirrored` code point. Arabic
  shaping matches ICU's Forms-B table exactly, which means extended letters
  such as Persian yeh stay in their base form as they do in vanilla.
- Windows/macOS vsync and frame limiting are wired through the same code
  paths but could only be exercised on this Linux machine. On macOS/Metal a
  present blocks once the layer's three drawables are handed to the window
  server, so with VSync off the loop still settles at the refresh rate (120 on
  a ProMotion display), one frame per refresh, which is all the display can
  show anyway. macOS switches backends in place like the other platforms; both
  that path and the re-exec it falls back to when no backend can be recreated
  are macOS-only and unexercised here.
- A backend disabled after a failed start stays disabled until that entry is
  edited out of `disabledBackends` in `options.txt`; there is no on-screen
  "retry this backend" control yet.
