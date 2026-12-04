# mcrender

A pixel-accurate reimplementation of the Minecraft: Java Edition **1.20.1**
title screen in Rust, with switchable graphics backends.

The GUI is authored once as a backend-agnostic draw list (textured quads plus
one panorama command); every backend consumes the same list, so the layout,
text and panorama stay consistent everywhere. Screens are built from a small
vanilla-style widget layer (buttons, cycle buttons, sliders, clipped lists),
so a new menu is layout plus actions rather than custom drawing code.

## First launch

A fresh checkout contains no Mojang art. The first start opens a
**Downloading Assets** screen and fetches, straight from Mojang's public
servers, everything the menu draws:

- the 1.20.1 client jar (fonts, GUI sheets, splash text, pack icon) and that
  version's asset index (title panorama, overlay, every language file, the
  menu's `sounds.json`, button click and `music/menu` tracks),
- the two built-in packs `high_contrast` and `programmer_art`, from the
  index's `minecraft/resourcepacks/*.zip`,
- the 1.20.5+ menu chrome (list wash and the two separators) and the 1.21.1 /
  26.3 panorama sets from the newest published versions.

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
| `gl1` | Fixed-function pipeline (OpenGL 1.x and GLES 1.1): client-side vertex arrays, no shaders at all. |
| `gl` | CLI-only generic fallback: desktop 4.6 → 3.3 → 2.1, then GLES 2.0/1.1, then desktop 1.2 (fixed function). The Video Settings page lists `gl4`/`gl3`/`gl2`/`gl1` separately instead. |
| `software` | CPU rasteriser, the reference used for verification. |

OpenGL contexts are created with glutin; rendering uses glow plus the legacy
matrix/client-array entry points (`glOrtho`, `glVertexPointer`, …) fetched
straight from the driver for the fixed-function path. The wgpu backends start
from baseline WebGPU limits and then widen them to the adapter's real texture
limits, so 4K surfaces work while old drivers still initialise; they choose a
non-sRGB surface/texture format so blending happens in the same space as
vanilla OpenGL.

### Settings, language and widgets

`options.txt` next to the assets is read and written in vanilla's format for
the keys this renderer implements:

```
guiScale:0            # 0 = auto, otherwise 1..max
maxFps:120            # 10..260, 260 = Unlimited
enableVsync:true
fov:70                # 30..110; 70 = Normal, 110 = Quake Pro
panoramaSet:1.20.1    # 1.20.1 | 1.21.1 | 26.3 (config only for now)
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

* `Options...` follows the 1.20.1 screen pixel for pixel: the title is at
  `y = 15`, the FOV slider and `Online...` top-align at `height/6 - 12`, and a
  30 px spacer row separates them from vanilla's two-column grid. Grid cells
  are 24 px apart (150x20 widget plus 5 px side and 4 px bottom padding); the
  grid is Skin Customization | Music & Sounds, Video Settings | Controls,
  Language | Chat Settings, Resource Packs | Accessibility, and Credits &
  Attribution in the last left cell. Telemetry Data is intentionally omitted.
  `Done` is 200x20 at `grid + 5*24 + 6`. Music & Sounds, Video Settings,
  Language, Accessibility and Resource Packs open a real screen; Skin
  Customization, Controls, Chat Settings and Credits & Attribution open a
  titled "not implemented" page instead of only logging the click.
* Every page below `Options...` uses the modern 1.21 section chrome: a 33 px
  header, a 33 px footer, the `gui/menu_list_background` wash over the option
  list (`y = 31` to `height - 31`) and 2 px separators at its top and bottom
  edges. The list wash is what vanilla 1.20.5+ draws, and High Contrast
  replaces it with opaque black. It is tiled at 32 px like vanilla's
  `blit(..., 32, 32)`, so Programmer Art's opaque dirt list background
  stays a fine dirt section instead of one giant stretched tile, and the
  header and footer strips keep the same dirt as the un-sectioned Options
  page. The title and rows keep their original coordinates: title at
  `y = 20`, first row at `y = 36`, rows 25 px apart. Accessibility and Video
  each have two 150x20 footer buttons at `height - 27` (Guide | Done and
  Apply | Done). The main `Options...` grid deliberately keeps its 1.20.1
  layout.
* `Video Settings...` is a custom Sodium-style page instead of vanilla's
  immediate-apply rows: two tabs (`General`, `Graphics`) at the top of the
  body and the full-width controls below them. `Apply` and `Done` sit together
  in the footer. Values are staged in a copy of the settings and only written
  when the page is applied; `Esc` discards the staged values. `Apply` keeps
  the page open, while `Done` applies and closes it.
* `General` has GUI Scale, Max Framerate and VSync, plus a half-width
  `Debug` toggle (the `--debug` overlay) on the row below them so it applies
  at once instead of waiting for `Apply`. `Graphics` cycles the
  backend, with every OpenGL generation listed separately (`OpenGL 4.6`, `3.3`,
  `2.1`, and `1.x (fixed)`), so the fixed-function path is opt-in and never
  hides behind a generic "OpenGL" entry. The FOV slider lives on Options and
  drives both the in-game FOV and the menu panorama projection. The panorama
  selector is gone for now; per-client panoramas will come back through
  resource packs.
* `Accessibility...` opens from the Options grid or the title accessibility
  icon. It shows all 21 vanilla 1.20.1 accessibility rows in their original
  order and pairings (Narrator through Panorama Scroll Speed). Chat Delay is a
  0.0-6.0 s slider in 0.1 s steps (0 reads "None", the rest "N. N seconds"),
  Notification Time is a 0.5x-10.0x slider in 0.1x steps around its 1.0x
  default, and the settings this renderer has no
  subsystem for remain faithful placeholders that log their translation key
  when used. Narrator is visibly grayed out and inert because the renderer has
  no narration backend. Panorama Scroll Speed is vanilla's 0..1 multiplier in
  1 % steps, defaulting to 100 % (1.0, two degrees per second), and it and
  Menu Blur (0% is fully off) are live, apply immediately and are saved when
  the slider is released; the Video page does not stage them.
* GUI Scale stores the user's preference unchanged. The effective scale is
  clamped to the window size when the UI is built, so a tiling window manager
  that has not resized the window yet cannot quietly rewrite 3 back to 2.
* The native window cursor follows the hovered control: horizontal resize on
  sliders (including while dragging), and the pointer hand on buttons, cycles,
  tabs, title buttons and language rows. Empty menu space uses the default
  arrow. Buttons and tabs keep the white hover outline while they are
  focused/recently used, not just while the pointer is over them. The hovered
  control and the last-used control may both highlight, but only one widget is
  ever the last-used one. Sliders use vanilla's dedicated `gui/slider.png`: the
  dark groove never highlights, only its light 8x20 handle does (hovered/focused
  handle sprite), and dragging maps the cursor to the handle's centre. The
  handle is nine-sliced with vanilla's clamped 4 px borders, so both its left
  and right bevel survive at 8 px wide. Button and slider labels are centred
  and use vanilla's scrolling-string motion when the text is wider than the
  widget.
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
  context is dropped first (two GL contexts cannot share one window), the new
  backend is created on the same window, and the process, its window and
  everything it holds keep running. Nothing is relaunched, so a shell running
  the game keeps its job, its log and any live connections. If the new backend
  cannot start, the previous one is recreated so the window keeps drawing and
  the Video Settings page stays open; a backend that fails at launch is added
  to `disabledBackends` and disappears from the cycle, so a broken driver
  cannot lock the renderer out.
* `--backend` pins a backend for one run (shown in Video Settings but not
  written to `options.txt` until the page is applied).
* Frame limiting uses the same 120/260 semantics as vanilla (260 = no limiter).
  The next deadline is kept on a fixed schedule and advanced by exactly one
  frame budget, rather than being reset from the actual start of the previous
  frame. If a timer wake is delayed, the already-due frame is drawn
  immediately and the schedule catches up instead of permanently reducing
  the sustained rate. Measured with VSync off: 60 cap = 59.6 fps, 120 cap =
  119.3 fps, 240 cap = 236 fps over 2 s (the remaining loss is scheduler
  preemption while another process is busy). Frames can arrive in short
  bursts after a delayed wake, because the lost intervals are recovered. With
  the limiter off, the event loop draws directly instead of going through a
  redraw-event round trip.
* The OpenGL backend reads the framebuffer back only for the `--capture`
  frame. It used to call `glReadPixels` and convert every pixel on the CPU
  every frame, which stalled the GPU pipeline: at 1642x1788 GL2 measured about
  15 ms per frame before and 1.21 ms after (GL1 1.08 ms, Vulkan 1.10 ms).
  The generic `gl` fallback also tries GLES 2.0 before desktop 1.2 now,
  because drivers that reject desktop 2.1 can still expose GLES 3.x; taking
  1.2 first silently dropped that backend into fixed function.
* All 145 locale files from the 1.20.1 asset index are listed, and resolve with
  an `en_us` fallback and support `%s`, `%1$s` and `%%`. Selecting a language
  retranslates every screen immediately. Only `en_us` and the selected locale
  are *parsed*: the list needs just each file's `language.name`/`language.region`
  strings, which are read out of the text without a full parse. Parsing all of
  them eagerly cost ~180 MB of the process's resident memory.
* Text uses the vanilla font providers (`ascii.png`, `accented.png`,
  `nonlatin_european.png`) with per-glyph advances, so Latin-1, Greek, Cyrillic
  and Hebrew render without a separate unicode font. Text is not bidi-reordered
  or shaped, so right-to-left locales show their glyphs in left-to-right order.

Resident memory on the reference machine at 845x480 with the Options screen
open: **145 MB with blur at 0 %** and **191-198 MB at 50 %** (sampled from
`/proc/<pid>/status`). The difference is the sharp panorama faces plus the two
baked blur levels; a `BlurKey` change now drops the previous chain before the
worker allocates the next one, and the 32 MB equirect the blur is built through
is handed back with `malloc_trim` as soon as the result is swapped in, so the
build-time high-water mark no longer sticks. The disk blur cache went from
1.5 GB to 121 MB, and a capture run (60 frames) takes 481-512 ms instead of
549-599 ms because startup no longer decodes the unused panorama sets.
Remaining bulk is the driver: the same frame costs ~137 MB on the software
backend, and llvmpipe adds roughly 60-100 MB of texture, tile and JIT memory
that the process cannot hand back.

`--screen options|video|language|accessibility|resourcepack` opens a screen on
startup, which is what the window-capture tests use.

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
`gui/widgets.png` and/or `gui/options_background.png` instead and get the
tiled `options_background.png` multiplied by 0.25, exactly like
`Screen.renderDirtBackground`, so they keep the classic dirt. A
panorama-only pack (like a title-screen pack) keeps the panorama. Screens
always draw the panorama and then the resolved `Assets::backdrop` on top, so
the switch happens in the same reload as the rest of the pack's textures and
no translucent art can ever black out a screen.

`Resource Packs...` is the 1.20.1 `PackSelectionScreen`, pixel for pixel: two
200 px lists at `width/2 - 204` and `width/2 + 4` running from `y = 32` to
`height - 51`, 36 px rows with a 13 px header (`(int)(9 * 1.5)`), so rows start
at `y0 + 4 + header = 49`; the title is at `y = 8`, the drop hint at `y = 20`,
and `Open Pack Folder` / `Done` are 150x20 at `height - 48`. Rows draw the
whole `pack.png` (or `misc/unknown_pack.png`) in the 32 px icon cell, the name
truncated to 157 px with an ellipsis and the description word-wrapped into the
two lines below it (`Font::wrap`, vanilla's `Font.split`), vanilla's red
`0xFF770000` bar for a pack without readable `pack.mcmeta`, and the
`gui/resource_packs.png` arrows over a hovered icon, one quarter per action
like vanilla's `PackEntry`: select on the right half of an available pack,
remove on the left half of an applied one, and move up/down on its top/bottom
right quarters. Both move arrows are always drawn and the one the stack does
not allow is dimmed, instead of disappearing. The scrollbar only appears
when a list overflows.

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
blur amount, FOV or window size changes; until it finishes the menus show the
sharp panorama, then switch to the blurred cubemap. Results are cached in memory
by (source hash, window size, FOV, blur) — one chain at a time, since each is
~30 MB and anything else is a disk read away — and written atomically to
`blur-cache/` beside `options.txt`, so a screen reopens instantly and the next
launch loads the cached faces. The folder is pruned to the four newest files
(`background::prune_cache`) at startup and after each write: one file is 30 MB
per window size, FOV and blur level, so ordinary resizing had grown it to
1.5 GB. Work is deferred briefly after a resize so the
window manager's provisional startup size cannot trigger a wasted 30 MB blur. Rendering only uses a blur chain whose key matches the current
settings; a cache miss falls back to the sharp panorama rather than showing a
stale blur. At 0-2% the sharp cubemap is used directly and no precompute is
scheduled.

## Accounts and the MCRender page

Options ends with `MCRender...`, beside Credits & Attribution. It is a tabbed
sub-screen in the same style as Video Settings:

- **Accounts** is a list built like the resource pack list: 36 px rows with a
  32 px icon, the account name and kind, a green marker on the one a launch
  would use, and a `Delete` button per row. The icon is the Microsoft logo for
  an account that signs in with Microsoft, and the same logo greyed out with a
  red line through it for an offline account. Hovering it shows the three
  overlay buttons in the pack screen's exact layout: the same 32 px
  `resource_packs.png` cells blitted over the same icon pixels with the same
  16 px split, except that the main arrow is the right-pointing play triangle
  (`(0,0)`) where an applied pack row shows the left-pointing deselect arrow
  (`(32,0)`). The left half plays that account, the right half moves it up or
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
in them. This renderer has no multiplayer screens yet, so accounts are managed
and refreshed but not otherwise used by a launch.

Microsoft's sign-in page names the application behind the client id, and the
shared public Minecraft client id this build falls back to belongs to Prism
Launcher, so the page says "Prism Launcher". Only an Azure application of your
own changes that: register one (public client, device-code flow allowed) and
set `MCRENDER_MSA_CLIENT_ID` to its application id. The sign-in panel only
states the name, so the game does not tell players about environment
variables.

## Accuracy

- Assets are downloaded from Mojang's public servers on first launch (the
  1.20.1 client jar and asset index, plus newer menu chrome), never copied
  from a local game installation. No screenshots are used as source data.
- Layout, GUI scaling, nine-slice buttons, splash transform, logo blur and font
  advances follow the decompiled 1.20.1 title screen. The menu is branded
  `Minecraft: Rust Edition Alpha <project version>` with a project copyright
  line, so the bottom text intentionally differs from vanilla.
- Verified numerically on this machine with frozen time and `--splash 0` (the
  splash line is otherwise chosen at random per process) and comparing pixels:
  - 854x480, Vulkan vs software: mean absolute error 0.046/255, no pixels
    differ by more than 32.
  - 1642x1788, GLES 3.0 (GLSL ES 300) vs software: mean 0.023/255, 0.0001% of
    pixels above 32.
  - 1642x1788, fixed-function vs software: mean 4.1/255, 2.4% of pixels above
    32 (fixed-function filtering and 8-bit blending per panorama pass).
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
  mid-session is replaced by the silent one instead of stopping the app.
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
- **Music & Sounds.** The page mirrors the current `SoundOptionsScreen`: a
  full-width (310x20) Master Volume row at `y = 36`, the ten categories two
  per 25 px row (Music | Jukebox/Note Blocks, Weather | Blocks, Hostile Mobs |
  Friendly Mobs, Players | Ambient/Environment, Narrator/Voice | UI), a
  full-width Device cycle, then Closed Captions | Directional Audio and
  Music Frequency | Music Toast. Volume labels are
  `options.percent_value` ("Music: 100%"), 0 is vanilla's "OFF"; the
  toggle reads "Closed Captions: OFF", cycles "Music Frequency: Default".
  Every label resolves through the language keys: the pack's `en_us` supplies
  1.20.1's strings, and the names Mojang renamed or added later
  (Narrator/Voice, Hostile/Friendly Mobs, UI, Closed Captions, Music
  Frequency, Music Toast) come from the current English strings in
  `src/assets/lang.rs`; a selected locale still wins. Sliders apply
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
  pages, and it stops when Master or Music reaches 0% until both are back.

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
sound, video, language, accessibility, resourcepack or mcrender), `--sound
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
- The bitmap font covers the default vanilla providers. Scripts that need
  `unifont` (CJK, Arabic, Devanagari, ...) are not rendered, so those rows in
  the language list fall back to the locale code.
- Windows/macOS vsync, frame limiting and backend switching are wired through
  the same code paths but could only be exercised on this Linux machine.
- A backend disabled after a failed start stays disabled until that entry is
  edited out of `disabledBackends` in `options.txt`; there is no on-screen
  "retry this backend" control yet.
