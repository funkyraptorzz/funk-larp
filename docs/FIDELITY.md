# Fidelity on Hustler

Everything Fidelity's branch `Perftest` had on December 24, 2026 (`736db74`), and where it is on this branch.

**What is new here has not been tried in the game before players get it.** It compiles, its tests pass, and its passes ran on a graphics card made in software. What a real card,
NVIDIA's libraries, a real controller and the game itself say to it comes from players: so far there are logs of an RTX 4080, a 4090 and a 5080, and none of a card
that is not NVIDIA's. "Ported" below means: the code is here and tested as far as that goes.

* [What is not here](#what-is-not-here)
* [What to look at first in the game](#what-to-look-at-first-in-the-game)
* [Every feature, one by one](#every-feature-one-by-one)
* [Programs](#programs): how Fidelity's shaders run beside Hustler's
* [Where it lies](#where-it-lies)

## What is not here

In the order of how much it matters to the picture and to play.

| What | What you would notice | Why |
|---|---|---|
| PCs without Resizable BAR, or with a Windows older than 11 24H2 | the game does not start there, and says so | the processor writes the card's memory in place. (NVIDIA's own way to it, `nvapi_cvv`, would only do without the newer Windows) |
| FSR and DittoSR as upscalers | nothing on an NVIDIA card; no upscaler of their own on others | they need AMD's library and a card to test with |
| Frame generation by FSR, Ditto and MVFG | an RTX 30 made its pictures with FSR. Here it has Intel's XeSS, or Streamline with `bin\winmm.dll` from CoinToss's release | each needs a presenter of its own |
| XeSS frame generation on a card without DLSS | AMD's and Intel's cards have no frame generation at all here | it wants to know of each picture what only DLSS is told by the game; the game's own upscaler asks nobody |
| Pads through SDL3 (Switch Pro, 8BitDo and others) | they need Steam Input here. In Fidelity they worked for who had put `SDL3.dll` beside it | nobody could try one |
| Both halves of a pixel program that works on 64 points, on AMD cards | not known: 695 programs of the pack look only at the first 32 | they are finished, and nobody has tried an AMD card yet |
| Numbers rounded and not cut when they are stored in 16 bits | hardly anything: bands in very smooth gradients, and averaged light 0.3 to 2 % darker, by calculation | it is decided inside 5,187 programs of `render.pack` |
| Reflex without NVIDIA's Streamline files | Reflex is greyed out without them. They come with CoinToss's release | Fidelity can ask NVIDIA's driver by itself, too; this program knows only the way through Streamline |
| A setting for how much of the card's memory all of it may take | only the game's own pool of textures and shapes has one | Windows says how much there is, and textures that are kept go by that |
| The interface left out of generated pictures at 3840x2160 | the HUD may flicker in generated pictures at exactly that size; at all others it is apart | there the engine lays the interface over the picture by itself |
| Trigger rumble as vibration | nothing known: whether the game ever asks for it is not | nobody could look |
| Large memory pages (2 MB) | a little processor time | the game's memory would have to be taken that way (`system/memory.rs`), and Windows wants a right for it that an installer gives |
| NVIDIA Aftermath | a crash of the card is described by Direct3D instead (`LARP_D3D12_DRED=1`) | that is there already |
| Frame generation switched on in a game that was started without it (CoinToss's newest version can) | it comes at the next start | the window's buffers would have to be Streamline's for everybody, also for who never wants it |
| Ray-traced lamp shadows switched on in a game that was started without them | they come at the next start, and the menu says so | the game makes room for them only as it starts, and would crash |
| The launcher that updates itself (pull request 2 to Fidelity) | nothing: no branch of Fidelity's has it either | it needs newer packages of this version to look for |
| LarpCity's automatic builds | nothing: packages are made by hand ([releases](https://git.gtahub.st/808squigg/Fidelity/releases)) | they are for LarpCity's server. A package must not hold `hustler.exe`, `render.pack`, `render.pipelines`, NVIDIA's or Microsoft's files, or anybody's saves |

Neither Fidelity nor Hustler has XeSS as an upscaler, or a resolution that changes by itself.

## What to look at first in the game

1. **The log's first start** (`logs\play.log`). No warning should end in ": left out": that is a change to the game's code that did not fit. (The two words alone
   stand in nearly every log, where draws are counted.) A line says how many programs are Fidelity's and how many could not be.
2. **Judge the picture from the second start on.** The first one translates Fidelity's programs while Hustler's stand in for them, and may stop for up to a
   minute where something is drawn for the first time.
3. **Ray Reconstruction alone, then with frame generation.** Another project forbids the pair because it once hung a card. Here cards stopped with both on, too:
   one half a minute into the world ([issue 9](https://git.gtahub.st/808squigg/Fidelity/issues/9)), an RTX 4080 after two minutes. But every card that stopped, by
   the logs there are, had ray-traced lamp shadows on Full, and version 4 ended it for the player who still had it. Should a card stop again, put those on
   Default first. Ray Reconstruction needs `nvngx_dlssd.dll` in `bin\dlss`. F10 says why, if it does not run.
4. **Street lights, the sun through leaves, reflections and water at GI Ultra**, by day and by night: the programs that are Fidelity's.
   `LARP_PC_RENDER_FIDELITY=0` in `env.ini` gives all of them back to Hustler, to compare. (The soft edges of lamps' shadows get coarser with it: Hustler's own
   programs for them do not go with each other.)
5. **Flowers and small things close by** (they blinked), **ripples on ponds** (they flickered), **glass with the camera under water** (it was black).
6. **The interface at 3440x1440**: the menu's map under the mouse, the radar, films with bars, the phone.
7. **The phone's clock against a stopwatch** with the frame-rate cap above 60: the game must not run fast.
8. **The controller**: haptics by cable and by Bluetooth, the triggers, the sound of the phone from the pad. `LARP_HAPTICS_LOG=1` writes levels into the log.
9. **Clothes with a tight weave**, in the sun and with Ray Reconstruction. If they have dark curved lines: F10, page Upscaling, "Texture sharpness", `nyquist`.
10. **Memory of the graphics card** (F9). Textures get more of it here than in Hustler, and those that are kept take what is free: some 22 of 24 GB in use is as it
   should be after long play. `LARP_STREAM_BUDGET_MB=6236` in `env.ini` only keeps the game's own pool from growing.

If something looks wrong, these leave out one thing at a time (`env.ini` beside `START.cmd`, one a line):

| Switch | Leaves out |
|---|---|
| `LARP_PC_RENDER_FIDELITY=0`, or hashes with commas | Fidelity's programs, or those alone |
| `LARP_LEAVE_OUT=<hashes with commas>` | everything that is drawn with these programs: it shows what one of them is for |
| `LARP_STEADY_CONSTANTS=0` | on NVIDIA cards, the other way Hustler's finished programs read their constants. (All of them are compiled again at the next start) |
| `LARP_WINDOW_FENCE=0` | that lit windows far away wait until the card has picked them |
| `LARP_PROBE_WORDS=0` | GI Ultra: light from probes behind the 65,536th |
| `LARP_AMD_GLASS_PREPASS=1` | on AMD cards, that the pass before breaking glass is left out |
| `LARP_VIEW_LIMIT=0` | the question whether a texture's number is one, before a program looks for it; on AMD cards, the sizes that are asked for by handles of their own. (Nearly all of them are compiled again at the next start) |
| `LARP_WATER_DISTURBER_ORDER=0` | the order of the water's ripples |
| `LARP_RR=off`, `LARP_RR_HIT=off`, `LARP_RR_SKIN=off`, `LARP_RR_RAW_REFLECTIONS=off`, `LARP_RR_TOKSVIG=0` | Ray Reconstruction, or a part of it |
| `LARP_RT_PREFER_STATIC_TRACE=0` | the ray structures' faster form |
| `LARP_RT_ROOM=0` | Ultra's room for the ray structures of the levels below it |
| `LARP_SUN_TILES=0` | the other form of the two programs that sort the sun's shadow into blocks, and that none is left dark by a quick look |
| `LARP_HAIR_TILE_SHADOWS=0` | the shadow of hair in the sun with the lamps' ray-traced shadows on Low |
| `LARP_FRAME_GENERATION=off` | generated pictures |
| `LARP_WIDE_CAMERA=ours`, `LARP_WIDE_MAP=interface` | what was measured of the camera and the map in a wide picture |
| `LARP_NO_MODS=1` | mods |
| `LARP_PRIORITY=normal` | the game's higher priority |

**Who has already played plain Hustler on the PC** is asked, once, before the game begins, whether to go on with a copy of Fidelity's saves, settings and keys. What was
there is kept in the folder `before-fidelity` beside it, in `%LOCALAPPDATA%\Hustler\data\7952987A`. If nobody asks, Fidelity was not found: `LARP_FIDELITY_DIR=<its
folder>` in `env.ini` says where it is.

## Every feature, one by one

**Ported**: Fidelity's, brought over. **Hustler's**: it was there already, as good or better. **Not needed**: it mended or sped up something a native program
does not have. **No**: see [above](#what-is-not-here).

### Shadows, light and reflections

| Feature | | |
|---|---|---|
| Sun shadows: leaves and fences by their real shapes, four rays a pixel | Ported | 20 programs |
| Sun shadows: every tile at the full rate, so tree shadows keep up with their trees | Ported | two programs, both or neither |
| Sun shadows: no dark squares on sunlit roads | Ported | blocks of 16 x 16 pixels in the light were taken for dark ones. Two of Hustler's programs did that, in the form Hustler ran them in; Vodka's players had the same. `render.pack` has both in the form that is right, too, and that one runs now ([PC_RENDER.md](PC_RENDER.md), "Blocks of the sun's shadow") |
| Sun shadows without rays: sunlit road is not left dark in blocks | New | one of the two leaves blocks out by a quick look at a small copy of the shadow maps, which is wrong with some PCs. It saves a little work and is left out. The cause and what cures it are from LarpCity's issue 4979 (6e656f73) |
| Sun shadows: hair does not glow with the sun behind or beside it while the lamps' ray-traced shadows are on Low | New | larp-more-better's, by way of Beer; Fidelity does not have it. The game has the sun's programs for hair run only with the lamps' shadows on Full, where nothing changes. `LARP_HAIR_TILE_SHADOWS=0` takes it back. Not seen in the game yet |
| Lamps' shadows: soft parts of the right darkness, no grainy columns | Ported | eight programs, all or none |
| Lamps' shadows: no faintly lit blocks of 8 x 8 pixels along the dark side of soft edges | Ported | the same programs: beside the light, their byte holds a small number that the lighting reads as up to 1.2% of the lamp. It is stored now so that full shadow is 0 (`shadow_atlas.hlsli`) |
| Lamps' shadows: no lit squares left behind where a shadow has moved | New | with the lamps' ray-traced shadows on Full, a pixel that had once been lit never lost the last 1.6% of the lamp in a tile with an edge in it. Fidelity has the same. The five programs that trace now make the last step (`shadow_atlas.hlsli`). Not seen in the game yet |
| Lamps' shadows: both halves of a tile agree on its lamps, also in the last rows of the picture | Ported | two of the three programs that make their masks. In Hustler's form of those the halves could part there at heights that end one to four rows into a tile (835, for one). Not seen in the game yet |
| Lamps' shadows: no black squares | Hustler's | its programs came from a translator that had it |
| Lamps' shadows: no dark boxes where more than 16 lamps with a shadow reach one block of 16 x 16 pixels (headlights on a night road) | Ported | r3d's. The game has room for 16 and left the others out |
| Decals on the ground: no black squares (seen in Fidelity at 3440x1440) | Ported | two programs. Pixels beside the edge of a decal took a place in its texture that was not theirs |
| Lamps far away and in mist: the shape of their light | Ported | six programs |
| Lamps that have a ray structure of their own cast shadows | Ported | nothing showed them before |
| Tile halves agree on depth and lights | Ported | |
| GI Ultra: reflections as traced and not blurred up from half the size, no dark lines, no dots | Ported | |
| GI Ultra: how far five kinds of reflected light reach | Ported | Hustler had three of them, with Medium's numbers |
| GI Ultra: probes read their own block | Ported | bright patches |
| GI Ultra: water reflections at full size | Ported | Vodka's |
| GI Ultra: all groups of the big passes run | Ported | the lower part of the picture could keep old light |
| GI Ultra: light from more than 65,536 probes | Ported | there are so many with DLAA or no upscaling at 3440x1440 and above, and at 3840x2160 and 5120x2160 with DLSS's finest modes, too: a dark band at the lower edge. Fidelity changes the console's programs; here the same change is made to the 348 finished ones |
| GI probes: light stays right after a change from Ultra | Hustler's | |
| Reflections: no light squares over cars, walls and glass after a change from Ultra, with Ray Reconstruction off | Ported | Tempo's |
| "Higher", a level between High and Ultra | Ported | |
| Light from probes: no trails behind what moves | Ported | |
| The light that reflections and probes find where their rays end | Fidelity's | two programs. Hustler's hand values over the way that gave Vodka's players on NVIDIA a grid of dots and trails in reflections |
| Bright fringes next to water at night | Hustler's | |
| Black, grey or flickering objects, squares in reflections, broken clouds, fog tiles | Hustler's | but for the flicker on NVIDIA cards: half of what helps against it is Fidelity's ([below](#speed-and-memory), "Constants that NVIDIA's driver cannot answer with old values"). Three programs lack what helps against dark squares; what they draw is not known |
| Sun shadows: a way around a fault of the driver on RTX 50 cards (616 to 620) | Hustler's | its program there is a fifth as long, so it may not meet the fault. Nobody has tried it with these drivers |
| Water and clouds | Hustler's | Compared number by number on made-up pictures: the same but for rounding. Hustler's stay |

### Ray Reconstruction

Hustler had none. All of Fidelity's is here: F10, page Upscaling, or `LARP_RR=on`; off by default.

| Feature | | |
|---|---|---|
| The model itself, and Super Resolution for every frame it cannot have | Ported | F10 says why |
| Surface data from the right pass, by NVIDIA's reference formula, the sky by NVIDIA's guide | Ported | |
| At least 32 places within a pixel; new beginnings after cuts, loads and changes of size | Ported | |
| Raw reflections, a ray for every point at every quality, rays that differ from frame to frame | Ported | |
| Distances and motion of what reflections show, moving cars and people in them | Ported | |
| Water, glass, wet surfaces, bumpy smooth surfaces, light under skin | Ported | |
| Sun shadows as traced, probes without old light | Ported | |
| Test switches `LARP_RR_PHASE`, `_AUDIT`, `_STRICT`, `_REACTIVE_MASK`, `LARP_RR=nohit` | No | only for finding faults. `LARP_RR=on` with `LARP_RR_HIT=off` does what the last one did |

### Upscaling, frame generation, HDR and pace

| Feature | | |
|---|---|---|
| DLSS modes and presets, tearing, vertical sync | Hustler's | who never chose a mode has Quality; in Fidelity it was Performance |
| Mode, preset, frame generation and Reflex change while the game runs | Ported | they wanted a restart. DLSS is on by default, with preset M |
| How long input takes, in the log | Ported | Fidelity says it with Skodar's frame generation alone; here it is said wherever Reflex runs, and in F9 as "input delay" |
| Sharpening after DLSS (NVIDIA's or a plain one) | Hustler's | Fidelity's was ported first; after version 5 it is AMD's RCAS, for NVIDIA's draws rims that break up thin bright lines |
| Exposure; HDR: white of the interface, the screen's brightest | Ported | |
| Frame generation: the interface apart, the engine's camera, no old picture after cuts and pauses, a film's bars stand still | Ported | the interface not at 3840x2160 ([above](#what-is-not-here)) |
| Fidelity's own way to generate pictures with NVIDIA's library, without Streamline | No | Streamline is the way here, and NVIDIA's library spaces the pictures |
| Switches of it and of Reflex: `LARP_FG_BACKEND`, `LARP_FG_HUDLESS` and `LARP_REFLEX_SLEEP`, which were rows of the launcher; `LARP_FG_PACE_MADE`, `LARP_SL_BUFFERS`, `LARP_SLFG_NO_CAMERA`, `LARP_STREAMLINE_LOG`, `LARP_STREAMLINE_VERIFY`, `LARP_MVFG_OFF` | No | those behind the third were only for finding faults |
| Frame generation by Intel's XeSS: F10, page Frames, "Frame generator", `xess` | New here | Fidelity has none. Straight through Intel's own files (`bin\xess`), without another's DLL in between; 2x on every card that is not Intel's; needs DLSS as the upscaler. After Tempo's and AlchemistVI's. **Never run on a real card yet** |
| 5x and 6x, and more than 2x on an RTX 40 (Fidelity's MFG unlocker) | Ported | the unlocker is **off by default**: F10, page Frames, "MFG Unlocker", or `LARP_MFG_UNLOCKER=1`. It changes two bytes of NVIDIA's library in memory, never a file, and only if they are the known ones; else the log says so and it stays at 2x. For RTX 30 cards CoinToss's release has `bin\winmm.dll` |
| The game does not run fast above the frame-rate cap | Ported | |
| Any frame rate from 1 to 1000 | Ported | type it into `settings.ini` or `LARP_FRAME_RATE`; the menu's row has the usual ones. Without a choice it is 120; in Fidelity it was the game's own 30 |
| No step in brightness as the phone comes and goes | Ported | |
| Textures' second detail bias; one-tap textures stay sharp | Ported | LarpCeption's, Legend's |
| How fine textures are under DLSS: as the game has it, or softer | Ported | against dark curved lines on clothes. Made for Fidelity, and not in `Perftest` yet. **As the game has it** until you change it: F10, page Upscaling, "Texture sharpness". It changes while you play |
| 16 samples also in programs with samplers of their own | Ported | roads and roofs at a slant |
| Textures read at the right detail where a shader reads them for some pixels only | Ported | dark specks on sunlit roads. It counts from the second start on, which prepares its shaders for some minutes. Up to version 5 it was an option |

### Ultrawide

| Feature | | |
|---|---|---|
| 3440x1440, 5120x1440, 5120x2160; new: 2560x1080, 3840x1600 | Ported | F10, page Display, at the next start |
| Interface in the middle; radar at the edge, 50 to 150 % | Ported | |
| All of the interface over the width (experimental) | Ported | `LARP_EXPERIMENTAL_VIRTUAL_HUD=1`. Its place and size count from the next start |
| Map, menus and films under the mouse | Ported | |
| Every pixel is drawn without DLSS | Ported | Hustler drew two thirds. `LARP_PC_SCALE=0.7` is faster. At 5120x1440 and 5120x2160 no more than 4096 across are drawn, also with DLAA |

### The game's own code

| Feature | | |
|---|---|---|
| Ripples and foam in order | Ported | on; `LARP_WATER_DISTURBER_ORDER=0` turns it off |
| Flowers and small things do not blink beside the player | Ported | |
| A thing that is gone while the frame still lists it does not stop the game for good | Ported | the engine looked for it without end |
| Room for 40,000 records of draws | Ported | full scenes could end the game |
| Glass seen from under water | Ported | Coroq's |
| Ultra+ ray structures, with the memory they need | Ported | F10, page Quality; in the launcher, page Ray tracing |
| Ultra's room for the ray structures of the two levels below it | New here | shadows of small things came late or flickered in a full street. Cards of 10 GB and more; `LARP_RT_ROOM=0` takes it back |
| Trees: detailed ones further out at High and Ultra | Ported | |
| Draw distance that stays as set | Ported | |
| Streaming memory grows with the card | Ported | Hustler only lowered it. With a lower number textures and shapes are coarser, but the pool stays at 6,236 MB; Fidelity's shrank, too |
| The game's watchdog waits while shaders are made; a draw waits for its shader up to a minute | Ported | what was left out in a first start stayed missing |
| The engine's async compute | Ported | F10, page Frames; off by default |
| The city at night: lit windows and street lamps | New | crsN's Nightlight Fix, which Fidelity does not have. **Off by default**: F10, page Quality, "Nightlight Fix", or `LARP_NIGHT_LIGHTS=1`. It counts from the next start. Below, "Night lights" |
| Cutscenes and the idle camera without black bars | New | which Fidelity does not have; as in VODKA. **Off by default**: F10 and the launcher, page Display, "No letterbox in cutscenes", or `LARP_NO_LETTERBOX=1`. The intro's title cards are a film with the bars in it and keep them. Not tried in this version yet |
| Films skipped, turning speed limit, rain and weather | Hustler's, and the films ported | `LARP_RAIN_FIX=1` and `LARP_WEATHER_FIX=1` are Hustler's and off by default |

### Settings, menu and start

| Feature | | |
|---|---|---|
| F10 by pages, honest levels, rows nothing reads are gone, five hidden settings | Ported | ambient and particle lighting, ray march, terrain, hair |
| Eleven languages | Ported | |
| RT Local or Sun Shadows at Full set what goes with them | Ported | |
| Vignette, dark edges, aim and speed vignette, heat haze, depth of field | Hustler's | the first three are a row each and not one for all. The one for aiming and speed counts from the next start |
| `env.ini`, `options.ini` | Ported | [SWITCHES.md](SWITCHES.md). A line there is nothing for here does nothing, and the log does not say so |
| First start takes over saves, storage, settings, keys and switches of Fidelity | Ported | nothing of Fidelity's is changed; who has played Hustler before is asked first |
| Export and import of settings, the performance preset | Ported | F10 |
| F9: generated rate, who made the picture; corner, colour, size and opacity | Ported | |
| Two repairs for AMD's compiler, which ended the game on an RX 9060 XT, 9070 and 9070 XT: sizes of buffers are asked for by handles of their own, and the pass before breaking glass (`cad3ecfdcdcf2a7d`) is left out | Ported | Hustler's finished programs have the first of the two forms, too (PC_RENDER.md, "No view behind the end of the heap"). No player with such a card has sent a log of Hustler's yet |
| Dark title bar; writing Chinese, Japanese or Korean does not open while playing, also not after another window was in front | Ported | |
| A window to type in where the game asks for a text | Ported | the console has its keyboard there; without a window the game heard that there is no such thing |
| Before its end the game hears both of the console's notices: it gets less of the machine, then it is put aside | Ported | it may get ready at the first one. Saves on their way are waited for as before |
| The game starts also where Windows' "bottom-up ASLR" is off ("no low addresses are to be had") | New | it takes the addresses before anybody else can. CoinToss's answer is a setting of Windows' (`be90dd2`) |
| The Z-ROX trainer with a pad | Ported | `LARP_TRAINER=1` |
| Mods (`.dll`, `.asi`) from the folder `mods` | Hustler's | the same loader. `START.cmd` had it turned off; it is on now |
| The log says what the game runs on (Windows, processor, memory and page file), and when the memory runs below its speed | Ported | |
| Single programs can be left out (`LARP_LEAVE_OUT`) | Ported | |
| Old names of switches (`DARNER_...`), another program's name for mods that ask for one (`LARP_HOST_NAME`) | No | |

### Controller, mouse and keyboard

| Feature | | |
|---|---|---|
| DualSense haptics by cable and Bluetooth at the PS5's strength, together with rumble | Ported | |
| The pad's speaker, the PS5's extra layers and trigger classes, light bar, Create button | Ported | the speaker over Bluetooth, too, and not while Windows plays on headphones |
| Touchpad moves and zooms the map | Ported | |
| A page for all of it in F10, live | Ported | |
| Create or View with Options or Menu opens the menu | Ported | |
| Windows' arrow goes away when a pad is taken, and comes back with the mouse | Ported | in the menus and on the map it stood where the mouse had left it |
| Mouse camera one to one, its own thread, prompts by device, adaptive triggers | Hustler's | |
| Picking locks and starting cars with the mouse, a weapon wheel that holds what the mouse chose (pull requests 3 to 5 to Fidelity, with the prompts) | Hustler's | |
| Slow mouse movement without steps | Ported | larp-more-better's |
| Fidelity's keys, several for one action, walking, radio, flight | Ported | |
| Aiming speed, click to punch, wheel and flight by mouse, options of the map | Ported | off or neutral by default, as in Fidelity |

### Speed and memory

| Feature | | |
|---|---|---|
| Ray structures that stay are built to be traced fast | Ported | larp-more-better's |
| Shared corners are unpacked once; lists of instances have room from the start | Ported | |
| The smallest levels of textures are unpacked in whole runs | Ported | LarpCity's: the same bytes, 4 to 29 times as fast |
| The driver may keep 2 GB of shaders | Ported | the launcher asks for it once, before the game starts, and has administrator rights for that step alone |
| Recording threads: eight | Ported | six or seven on a processor with 15 threads or fewer |
| The game's threads on the processor's fast cores (`LARP_CORES`) | No | nobody has measured what it brings |
| 16-bit arithmetic of the card in translated programs | Ported | on. Those are 27 programs |
| `LARP_FAST_MULTIPLY` | Ported | off by default; only for the programs translated here |
| Programs that write where the game has bound nothing find an empty place to write, not one to read | Ported | LarpCity's: cards of the RTX 50 series were lost when the world came |
| No program looks for a texture or a buffer behind the end of the list of all of them | Ported | cards hung or were lost by it in Fidelity. Hustler's finished programs are changed on their way to the driver ([PC_RENDER.md](PC_RENDER.md#no-view-behind-the-end-of-the-heap)) |
| The step that compiles shaders before play, textures kept by Windows' budget | Hustler's | |
| A card that is gone ends the game within two seconds, with what is known of it; a shader a draw waits for is compiled as fast as the game runs; no more threads compile than memory is there for | Ported | it could stand still without a word |
| What DLSS and Ray Reconstruction held goes back to the card after they are switched off; without frame generation's own window the picture comes by the usual way | Ported | |
| No frame waits for the log, for shaders of what fades in, or for texture rows that can come later; a notice says when the picture stands still for shaders | New | Darner's, from its build of Hustler |
| Command-list threads, sending in parts, reused descriptors, shadow buffers | Not needed | they sped up the translation of the console's command lists. There is none here, and Hustler copies the game's buffers itself |
| A texture that could not be loaded is tried once more | Ported | it stayed broken |
| Constants that NVIDIA's driver cannot answer with old values | Ported | Fidelity's translator writes programs that way, but for one number in each, which has a safe place in Fidelity and none here. Hustler's are finished, and read constants at rows the driver knows: flickering textures, leaves, windows and lamps on NVIDIA cards. Both are changed on their way to the driver (`rows.rs`, [PC_RENDER.md](PC_RENDER.md#constants-at-rows-the-driver-knows)). `LARP_STEADY_CONSTANTS=0` leaves them as they are |
| Lit windows of buildings far away are drawn when the card has picked them | New | Obuk0's and BUZZARDGTA's, from VODKA: on AMD cards whole towers had every window white, or flickered. Fidelity does not have it. `LARP_WINDOW_FENCE=0` leaves it out ([PC_RENDER.md](PC_RENDER.md#barriers)) |
| Threads that read the game's files, by processor and memory | Ported | Hustler had 2 to 6 of them. `LARP_DSTORAGE_WORKERS`, and "Storage workers" in the launcher, as in Fidelity, but 8 of them with 16 or 24 GB of memory, where it has 4 or 6. The others help when much is waiting, as while a world is loaded ([PC_SYSTEM.md](PC_SYSTEM.md#files)) |
| `LARP_RT_POSITIONS_MB` | Not needed | there is one 4 GB space for ray structures, filled as needed |
| `LARP_KEPT_MIPS_MB` | No | kept textures go by what Windows lets the game have of the card, and no setting lowers that |
| Reverb off, sound's memory held in place | No | both were off unless somebody asked for them |

### Launcher, and what is around it

| Feature | | |
|---|---|---|
| Fidelity's launcher | Ported | `Fidelity-Enhance.exe`. It makes the game's program and starts it, as `SETUP.cmd` and `START.cmd` do: [../launcher/README.md](../launcher/README.md) |
| Presets, and the player's own | Ported | those saved in Fidelity can be put into `profiles`. The ones for cards of 12, 8 and 6 GB no longer hold down kept textures |
| One place for each setting | Changed | a row is a line of `settings.ini`, the same as F10's; what F10 lacks is in `options.ini` |
| An `options.ini` of Fidelity's | Ported | taken apart into the rows; the old file stays as `options.ini.fidelity` |
| Copies of the saves before each start, the last starts and their logs, all logs in one file to send | Ported | |
| Folders for data and cache elsewhere, and what is there comes along | Ported | |
| What the game needs of the PC, and why it ended, in words | Ported | |
| A copy of the game that lacks `ttdb_graphics.ttpf` is named, before the start and after the end this brings | New | Fidelity had it in its documents |
| All shaders compiled before playing | Ported | with how far it is; `COMPILE-ALL.cmd` does the same |
| Taking over from a Fidelity of one's choice | New | page Game |
| Ray Reconstruction's `nvngx_dlssd.dll` is copied from a Fidelity beside this folder | New | Hustler has no use for it |
| Rows of the emulated console: shader heap, kept textures, ray structures' memory, translator's threads, `dry run`, `play set` | Not needed | there is no such thing here, but for the 2 GB of shaders ([above](#speed-and-memory)) and `play-set.txt`, which is still read |
| Credits | kept whole, with Hustler's | [README.md](../README.md#credits) |

## Programs

Hustler comes with a finished program for each of the game's shaders (`bin\render.pack`); nothing is translated while playing. Fidelity changed some of the
game's shaders, and that cannot be done to a finished program. So 76 programs are Fidelity's here, 4,699 more for one fix (below), and all others Hustler's:

* **47 were written by hand** (`crates/hustler-pc/shaders/fidelity`): the sun's shadow near and far, the lamps' shadows and what smooths them, what the
  light's and the reflections' rays hit, the probes' light over time, and the decals on the ground. They are compiled into `hustler_game.dll`.
* **17 are translated on the player's PC** from the game's own, by Fidelity's translator (`crates/larp-shader`) with its rules for these programs.
* **12 more are translated only while Ray Reconstruction is on**: they hand on rays as they were traced.

`crates/hustler-pc/src/render/fidelity/list.rs` has them all, with what each does another way. The game's own program is needed for a translation. The first
start meets it when the engine makes its pipelines, and keeps it in the cache folder (`pipelines\pc\fidelity`); later starts have it, and the translation, from
there, before play. Whatever cannot be translated, or the card refuses, stays Hustler's, and the log says why. Programs that hand something on to each other
in another form are Fidelity's together or not at all.

One of Fidelity's fixes is for no program in particular: textures that are read for some pixels of a surface only got the wrong level of detail. In Fidelity
every program was translated, so every one had it. Here Fidelity's translator makes each pixel program that reads this way, 4,699 of about 8,500, beside the
game, and the next start has them. (`LARP_TEXTURE_DETAIL_FIX=0`: they stay Hustler's.)

Six more are translated only with the Nightlight Fix on ("Night lights", below).

One more difference is in how the two were translated, and is not known to show. The console works on 64 points at a time, NVIDIA's cards on 32, so two halves
have to meet whenever they exchange something. Fidelity's translator has them wait for each other every time here (what it can save of that, `LARP_WAVE_SYNC`,
is off in this version unless it is asked for); in Hustler's programs two places in memory take turns instead. Vodka does so as well, and there it gave players on NVIDIA a grid of dots and trails in reflections until it was turned off (its pull requests
2835 and 3213). So the two programs behind that light, CS_IrradianceCache_Shade and CS_IrradianceCache_ShadeSecondary, are Fidelity's, and two of the three that make the masks
of the lamps' shadows. 28 more of the pack go by two places: the third of those, fog and tiles of lights among them. If something flickers there on NVIDIA, look here first: such programs belong into the list, too.

`LARP_PC_RENDER_FIDELITY=0` leaves all of them Hustler's, a list of hashes those alone.

A program that `render.pack` does not have at all is translated, too, instead of drawing nothing.

**Checked here:** 21 of the game's programs that were at hand translate, 19 of them bind (two read memory in a way only Fidelity's own renderer can serve, and
stay Hustler's), and a card made in software accepts the hand-written ones. Only a sample of the pack (1,697 programs of 19,169) could be looked at.

### Night lights

crsN's Nightlight Fix ([crsN/crsn-nightlight-fix](https://git.gtahub.st/crsN/crsn-nightlight-fix), `3b2cce9`), as an option that is off by default. With it off
nothing of it is there: the six programs are Hustler's, none of its waits are added, and the engine is asked for nothing. (One wait for the windows far away is
there without it, too: [PC_RENDER.md](PC_RENDER.md#barriers).)

* **Windows.** The game draws a building's windows near by with one kind of program and far away with another, and the two do not agree on which rooms are lit. With
  the option on the five programs are translated on the player's PC, and all of them light a room by the same rule: by where it is in the city and by which night
  it is (`crates/larp-shader/src/emit/window_rooms.rs`). About 15 of 100 rooms are lit. Three stairwells crsN measured, and about one in eighty other columns of
  6 by 6 m picked by their place, are lit on every floor every night: where the other stairwells are nobody knows. A night is from noon to noon. Far windows go over
  to the rule from 17 to 19 o'clock and back to the game's own colours from 5 to 7. A sixth program picks which far windows are drawn. It no longer drops
  those it took to be behind something, and the renderer waits before it and behind it, for it hands numbers on to the draws.
* **Street lamps.** From 24 m on, where the lamp's own model hands over, the street under a globe lamp gets its light from the game's table of distant lights, up to
  850 m away (`crates/hustler-pc/src/engine/night_lights.rs`). Fourteen kinds of globe lamps are known by their colour and strength; others stay as they are.

The clock is the game's own, read once a frame (`engine/weather.rs`, `engine/rain.rs`; neither `LARP_WEATHER_FIX` nor `LARP_RAIN_FIX` has to be on). In a first
start with the option on the programs are translated while playing, as all of Fidelity's are; the next start has them before play.

**Checked here:** the rule itself, by running translated code of made-up programs with the places of the game's; the clock and the lamps' profiles, by crsN's own
tests. The game's six programs were not at hand, and nobody has seen it in the game with this renderer yet.

## Where it lies

| | |
|---|---|
| `crates/larp-shader` | Fidelity's translator, whole |
| `crates/hustler-pc/src/render/fidelity` | which programs are Fidelity's, how they are bound and kept |
| `crates/hustler-pc/shaders/fidelity` | those written by hand, and how to compile them |
| `crates/hustler-pc/src/render/rr` | Ray Reconstruction |
| `crates/hustler-pc/src/streamline`, `src/dlss` | frame generation, DLSS |
| `crates/hustler-pc/src/engine` | changes to the game's code. Each compares the bytes it finds first. If they are others, most that came from Fidelity are left out with a line in the log; twelve that the rest stands on stop the start |
| `crates/hustler-pc/src/settings`, `src/panels`, `src/switches.rs`, `src/fidelity.rs` | settings, F10 and F9, switches, taking over from Fidelity |
| `crates/hustler-input` | pads, haptics, mouse and keys |
| `crates/larp-game/src/settings.rs` | the table of all settings |
| `locales` | the menu's languages |
| [PC_RENDER.md](PC_RENDER.md), [PC_SYSTEM.md](PC_SYSTEM.md) | how the renderer and the rest work, Fidelity's parts included |
