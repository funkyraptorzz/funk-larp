# Switches

Nearly everything a player may want to change is in the game's F10 menu, which keeps it in `settings.ini` in the data folder
(`%LOCALAPPDATA%\Hustler\data\7952987A`). A few things are switches of the environment instead: those that are only of use to somebody who looks for a
fault, and those that a start needs before there is a menu.

## Where they are written

`env.ini` beside `START.cmd` holds them, one a line:

    ; what I play with
    LARP_SKIP_INTRO = 1
    LARP_FRAME_RATE = 141

A line that begins with `;` or `#`, and every name that does not begin with `LARP_`, means nothing. A name with nothing after its `=` takes the switch
away. The file counts more than anything else: more than the environment the game was started with, and more than `settings.ini`. An option that a switch
sets is shown in the menu as it is, and cannot be changed there. `START.cmd` clears whatever `LARP_` switches its own window happens to have, so that only
the files count.

`options.ini`, which the launcher writes, is read from the same place, before `env.ini`; the launcher of this version ([launcher](../launcher/README.md)) puts only
into it what is not in the menu. One of Fidelity's launcher is read as well: what it says of Fidelity's own renderer means nothing here and is left out.
`play-set.txt`, the switches a package of Fidelity's may come with, counts least, and not at all with `play_set = off` in `options.ini`.

`START.cmd` itself names the game's folder (`LARP_GAME_DIR`, from `game-dir.txt`), the data folder and the cache (`LARP_DATA_DIR`, `LARP_CACHE_DIR`), and how
much of the disk unpacked textures may take (`LARP_DSTORAGE_CACHE_GB`, 15; 0: none). The launcher does the same.

## From Fidelity

When there are no saves, no storage and no `settings.ini` here yet, the first start looks for Fidelity's and copies them: saves, storage, the settings with
what the menu kept beside them, the keys, and the switches of its `options.ini` and `env.ini`. It looks beside its own folder and beside the folder that is
in, each time two folders deep, and in `%LOCALAPPDATA%`; if the data is not in Fidelity's own folder, it is where `data_dir` in `options.ini` says. Of several
it takes the one with the newest save. Nothing of Fidelity's is changed.

Who has played here before is asked, once, before the game begins, whether to go on with a copy of Fidelity's. If so, what was here is kept in the folder
`before-fidelity` beside it (and `bindings.ini` as `bindings.before-fidelity.ini`): to have it again, end the game and move it back. `fidelity.txt` in the data
folder says that this was answered; without that file it is asked again.

Who says where Fidelity is, by the switch below, gets what is missing in any case: the keys, for one. They count if there is no `bindings.ini` beside
`hustler.exe` yet; if there is one, F10 has a row for Fidelity's usual keys on the page "Controls".

| Switch | |
|---|---|
| `LARP_FIDELITY_DIR` | the folder to take it from (Fidelity's own, its `data`, or `7952987A` in there); `none`: from nowhere, and nobody is asked |
| `LARP_PC_SETTLE` | `1`: this start takes over what there is and writes the files a first start makes, and ends; the launcher does that first, so that it shows the player's own settings |

## For playing

| Switch | Values | |
|---|---|---|
| `LARP_SKIP_INTRO` | `1` | the intro is skipped, straight to the menu |
| `LARP_SKIP_BINK` | `1`, `all` | films that play once are skipped; all are, and the menus' backgrounds stay dark |
| `LARP_PRIORITY` | `normal`, `above`, `high` | how much the game counts before other programs; high unless it says otherwise |
| `LARP_CONSOLE` | `series-s` | the engine's settings for the smaller console |
| `LARP_GAME_LANGUAGE` | `en-US`, `fr-FR`, ... | the game's language; that of Windows unless it says otherwise |
| `LARP_LANGUAGE` | `en`, `de`, `fr`, `pl`, `tr`, `zh-CN`, `zh-TW`, `es`, `pt-BR`, `ru`, `it` | the menu's language (it is in the menu, too) |
| `LARP_OWNED` | names with commas | add-ons the player has |
| `LARP_NO_MODS` | `1` | nothing of the `mods` folders is loaded |
| `LARP_MODS_DIR` | a folder | one more folder with mods |
| `LARP_VSYNC` | `1` | every picture waits for the screen |
| `LARP_NO_TEARING` | `1` | no picture is shown while the screen draws |
| `LARP_STRETCH` | `1` | a picture of another shape than the window is stretched over all of it, instead of black beside it |
| `LARP_NO_LETTERBOX` | `1` | no black bars above and below the picture in cutscenes and on the idle camera (F10, page Display, "No letterbox in cutscenes", has it, too). The title cards of the intro keep theirs (not tried in this version) |
| `LARP_DARK_TITLE` | `1`, `0` | the title of an ordinary window is dark, or as Windows makes it by itself; it goes with Windows' own programs unless it says otherwise |
| `LARP_IME_DETACH` | `0` | what writes Chinese, Japanese or Korean letters works in the game, too, and gets its keys first |
| `LARP_WIDE_MAP` | `interface` | in a picture wider than 16:9, if what is dragged on the map does not stay under the pointer |
| `LARP_EXPERIMENTAL_VIRTUAL_HUD` | `1` | in a picture wider than 16:9 all of the interface goes by the settings `hud_placement` and `hud_scale`, not the radar alone, from the start of the game (experimental) |
| `LARP_ANISO` | 0 to 16 | texels along a slanting surface; 16 unless it says otherwise |
| `LARP_TEXTURE_BIAS` | `sharp`, `softer`, `nyquist`, `softest`, or 0, 0.5, 1, 2 | how fine textures are under DLSS, in levels softer than the game has them (F10, page Upscaling, "Texture sharpness"): against dark lines on clothes. `sharp`, the game's own, unless it says otherwise |
| `LARP_MFG_UNLOCKER` | `1` | frame generation above 2x on an RTX 40 card (F10, page Frames, has it, too). It changes NVIDIA's library in memory (`streamline/unlock.rs`); a library with other code in it stays as it is, and the log says so |
| `LARP_FRAME_GENERATOR` | `dlss`, `skodar`, `xess` | who makes the pictures between two (F10, page Frames, has it, too). `xess` wants Intel's `libxess_fg.dll` and `libxell.dll` in `bin\xess` |
| `LARP_XESS_PATH` | a folder | where Intel's files lie, if not in `bin\xess` |
| `LARP_XESS_INTERFACE` | `moved` | Intel's library moves the interface along with everything else, instead of laying it over its pictures (to compare: what is written on the screen is torn when the camera turns). In HDR it always does |
| `LARP_TEXTURE_DETAIL_FIX` | `0` | textures are read at the right detail where a shader reads them for some pixels only, by Fidelity's form of each such shader; without that roads in the sun have dark specks. `0`: those shaders stay Hustler's (to compare). A change compiles about 6,500 of the game's pipelines at the next start |
| `LARP_NIGHT_LIGHTS` | `1` | the city at night after crsN's Nightlight Fix (F10, page Quality, has it, too): the same windows are lit near by and far away, others each night, and globe street lamps light the street up to 850 m away (not tried in the game). It counts from the start of the game |
| `LARP_RT_ROOM` | `0`, `1` | the two levels of ray-tracing structures below Ultra (F10, page Quality) have the room Ultra has, so that shadows of small things do not come late or flicker in a full street: 200 MB more of the card's memory. Unless it says otherwise that is so with cards of 10 GB and more. `0`: never. `1`: with every card. It counts from the next start |
| `LARP_RT_PREFER_STATIC_TRACE` | `0` | what rays go through is built the way the engine asks, not always the way that is fastest to go through |
| `LARP_SUN_TILES` | `0` | the sun's shadow is sorted into blocks of 16 x 16 pixels by the form of Hustler's two shaders that is right about them, and no block is left dark because of a quick look. `0`: by their usual form and with that look, which may take sunlit blocks for dark ones: dark squares on roads (to compare). A change compiles two shaders at the next start |
| `LARP_HAIR_TILE_SHADOWS` | `0` | people's hair has its own shadow in the sun also with the ray-traced shadows of lamps on Low, where they are unless somebody chooses Full; without it hair with the sun behind or beside it glows all through (not tried in the game). With the lamps' on Full it is the same either way. `0`: as the game has it (to compare). It counts from the start of the game |
| `LARP_STREAM_BUDGET_MB` | a number | memory for textures and shapes that come from the disk; unless it says otherwise the console's, more with room for it, and a third of a card with 10 GB or less |
| `LARP_FAST_MULTIPLY` | `1` | on NVIDIA cards the programs that are translated here ([FIDELITY.md](FIDELITY.md)) are shorter: a multiplication is a plain one also where it is not proven that the picture stays the same (experimental; not tried in the game). Those of `render.pack` stay as they are |
| `LARP_STEADY_CONSTANTS` | `0`, `1` | on NVIDIA cards the shaders of what is drawn read their constants in a way that the driver cannot answer with old values; those make textures, leaves, windows and lamps flicker. `0`: they stay as they are. `1`: the same with every card. A change compiles the shaders once more at the next start |
| `LARP_WINDOW_FENCE` | `0` | lit windows of buildings far away are drawn when the graphics card has picked them. Without that every window of a tower can be white, or flicker, most of all on AMD cards. `0`: the game's own way, without the wait (to compare) |
| `LARP_PROBE_WORDS` | `0` | GI Ultra has the light of every probe, also where there are more than 65,536 of them: with DLAA at 3440x1440 and above, and at 3840x2160. `0`: as Hustler's finished shaders have it, with a dark band at the lower edge there (to compare). A change compiles 348 shaders once more at the next start |
| `LARP_VIEW_LIMIT` | `0` | Hustler's finished shaders look for textures and buffers only where there can be some, also when the game's data has a number that is none; cards hung or were lost by that in Fidelity. On AMD cards they also ask for sizes in a way that its compiler does not fall over. `0`: they stay as they are. A change compiles nearly all shaders once more at the next start |
| `LARP_SUBRENDER_WORKERS` | a number | threads that record the frame: 5, as the engine has them, or more; as many as the processor is good for unless it says otherwise |
| `LARP_DSTORAGE_WORKERS` | 1 to 64 | threads that read and unpack the game's files; unless it says otherwise as many as the processor has, up to 8 with 16 or 24 GB of memory, 12 with 32, 16 with 64, 24 with more, and 4 with 12 or less. All but the first 2 to 6 help only when much is waiting, as while a world is loaded |
| `LARP_PERF_OVERLAY` | `mini`, `1` | the panel of F9 is there from the start: how fast the game runs, or all of it (it is in the menu, too) |
| `LARP_TRAINER` | `1` | the menu of the Z-ROX trainer can be used with a pad, and the game does not hear what is pressed for it |
| `LARP_WEATHER_FIX` | `1` | the weather goes on by the seasons' own tables (after sov87's fix) |
| `LARP_RAIN_FIX` | `1` | it rains again between missions (after Enlil's and KetcappDev's fixes) |
| `LARP_PARACHUTE_GUARD` | `1` | for the parachute mission, in which the engine reads past the end of what it has |
| `LARP_WATER_DISTURBER_ORDER` | `0`, `probe` | ripples in the water go by the order the threads happen to have, as on the console, and may flicker; it is only counted how often they would. They have their order unless it says otherwise |
| `LARP_DS_BT_BUFFER` | 8 to 255 | how much of the haptics a DualSense on Bluetooth holds before it plays them, about that many milliseconds: 64 unless it says otherwise. With less they are felt sooner (32 or 16 on a good link), with more they last through a link that stalls |
| `LARP_DS_BT_MIN_RATE` | a number | how often a second a DualSense on Bluetooth has to be heard from to get haptics and sound: 100 unless it says otherwise. A slower link would lose its buttons over them, so the pad rumbles by itself there. `0`: any link will do |
| `LARP_MNK`, `LARP_DUALSENSE` | `0` | mouse and keyboard, or a PlayStation pad, are not read by the game's input |

Every option of the menu has a switch as well; the menu says its name when it is set. `larp-game`, `settings.rs`, has all of them (`env:`), with the words they
understand.

## When something goes wrong

| Switch | Values | |
|---|---|---|
| `LARP_LOG` | `warn`, `info`, `debug`, ... | how much the log says (`logs\play.log`) |
| `LARP_LOG_FILE` | a file | the log goes there |
| `LARP_D3D12_DEBUG` | `1` | Direct3D's debug layer is asked (slow, and Windows must have it) |
| `LARP_D3D12_DRED` | `1`, `faults`, `light`, `0` | what the card did last is said when it is lost; only the address it could not read (either can cost most of the speed on some cards); only what it was at, which costs little; never. Without it, the start after one that lost the card asks the player: with a yes that one keeps all of it and the four after it the light form, else none does |
| `LARP_STACKS` | seconds with commas | what every thread is doing is said so long after the start (`60,120`), to find what a game that stands still waits for |
| `LARP_PC_FILES` | `1` | which files are opened |
| `LARP_NO_ADVISOR` | `1` | nothing is said of memory that runs slower than it is made for |
| `LARP_HAPTICS_LOG` | `1` | every five seconds, while a DualSense plays them: how much came of the game's haptics and of its sounds for the pad's speaker, how loud, and how much of it the pad was given |
| `LARP_PC_RENDER_FIDELITY` | `0`, hashes with commas | the programs for the card are all those of `render.pack`, or these are, instead of the ones that are translated here |
| `LARP_LEAVE_OUT` | hashes with commas | nothing is drawn with these programs, and the driver is not asked to compile them: to see what one is for, or where a driver falls over one |
| `LARP_AMD_GLASS_PREPASS` | `1` | on AMD cards the pass before glass that can break is drawn, too. It is left out there unless it says otherwise: AMD's compiler fell over it on RX 9000 cards |
| `LARP_FP16_FULL`, `LARP_QUAD_BRANCHES` | `0` | those translated here do not use the card's own arithmetic of 16 bits, or branch for each pixel alone where a texture is read behind the branch, and not for four together |
| `LARP_RR_...` | | what Ray Reconstruction is told, to compare (`render/rr/mod.rs`) |
| `LARP_PC_RENDER_...`, `LARP_PC_...` | | the renderer's and the engine's own; see where they are read |
