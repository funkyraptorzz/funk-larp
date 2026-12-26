# The PC renderer

The game's own renderer decides what to draw; on the console it wrote packets for the console's graphics chip. Here the engine's functions that wrote
those packets are ours, and they make ordinary Direct3D 12 calls on Windows: `crates/hustler-pc/src/render`. The device the engine asks for everything,
its queues, lists and fences, the loading of the game's textures and the picture on the screen are ours as well. Nothing stands between the engine and
Direct3D, and nothing is translated while the game runs: its shaders were rebuilt once, as PC programs, and lie finished in a pack. (Some 60 of them Fidelity
changed. Those are made on this PC when they are first met, and kept: [FIDELITY.md](FIDELITY.md), "Programs".)

The rest of the system is in `docs/PC_SYSTEM.md`.

## The engine's functions

`hooks.rs` has the table, with `hooks_rays.rs` for ray tracing: 84 functions. A place is compared with what this build of the game has there before the first one is changed; one
difference and nothing is changed, and the start stops with an error.

* **Ours**: draws (five kinds), dispatches (graphics and compute contexts), clears, copies, queries, barriers, structures for rays and their memory.
  The engine's code does not run.
* **Passed on**: waits for other queues, writes behind the work, segment ends. The engine's code runs and puts them into its own list, which is an
  object of ours; our list ends before them (see "Submission").
* **Listened to**: lists taken, a texture's first use in a segment, the writing of a view's record, entries of its ready tables, the arena, buffers made, unlocked and released, the end
  of a query segment, the end of the frame.

Calls are entered with every argument register and the vector registers kept. Nothing unwinds into the engine: a panic is counted, the call
returns. A hook of a context that comes from inside another of the same context is refused and counted (`busy`).

A yes or no among the engine's arguments is one byte; the rest of its register is whatever was in it (`hooks::yes`).

## The engine's state

`engine.rs` has the places in the engine's context that passes write and the flushes read: targets, viewport, scissor, topology, vertex and
index buffers, root tables and constants, the pipeline or the program, and the mask of what changed. The mask is used for the engine's tables
only; everything else is compared with what our list has.

There is one main graphics context (`+0x75DEFE8` points at it) which other code of the engine borrows, one graphics and one compute context for each
recording thread, and more for async compute: 11 in all, 9 without async compute. A recorder belongs to a context, not to a thread.

Constants with nothing bound have a record of their own at `+0x75E7540` (views at `+0x75E7570` and `+0x75E7598`): an empty slot is named by
these, never by nought.

## The card

`card.rs`. A console has one graphics chip and its game never asks what that can do. A PC has any card, or several, so this is asked first: shader model
6.6, a million views (binding tier 3), memory filled in piece by piece (tiled resources tier 2), mesh shaders, ray tracing out of ordinary programs
(DXR 1.1), enhanced barriers, and memory of the card's that the processor writes in place (resizable BAR). The first card that has all of it, in
Windows' order for games, is the one; if there is none, the game does not start and the message says what each card lacks.

The device and the queue for graphics are made here, before anything asks for one, with the debug layer (`LARP_D3D12_DEBUG=1`) or the record of
what the card is at (`LARP_D3D12_DRED=1`) in front of it if they are wanted.

## The device

`device.rs`. The engine asks one object for everything it draws with, by the places of its methods in the console's table (160 of them). It was found
to call 45 of those; it calls them through twelve copies it keeps of the device's address (`+0x75DEFF8` to `+0x75DF048`, and `+0x8759D00`), so
the object itself is ours and not a few of its methods. Everything else in the table answers "not there" and is said once in the log, with who
called it (`objects::missing`). Methods that give back a structure get the place for it first and the device second.

What it hands out is what the engine's own code goes on with. Nothing on the card is made for it:

| asked for | is |
|---|---|
| a buffer or a texture | an object that says what it was described as and where it lies in the title's memory (`resources.rs`): in memory the engine has, at a handle of our loader's (see "The files' textures"), or in memory of its own from the title's allocator |
| how large something is | the console's answer, by its way to lay out textures (`sizes.rs`): the engine checks its files against it |
| a view's record | ours, see "Records"; a sampler's is a number in 16 bytes (`samplers.rs`), a target's says object and view (`targets.rs`) |
| a pipeline | the description in the words of the list on disk (`created.rs`) |
| a queue, a list, memory for lists, a fence | see "Submission" |
| a root signature, a heap for queries, a signature for indirect commands | an object that is only there: ours do without theirs |
| what it can do, its screens | what the engine's data and programs are made for |
| the beginning of a frame | see "Pace" |

**An object's place is never memory of something else later.** The engine's code (and ours) looks at objects it may have let go of; the places are ours
for good, the first thing in one says whether an object is there, and a place rests until 1,024 others were used. So a texture of ours goes when the
engine lets go of its object (`Hears::gone`), and no thread has to look for those that went.

### Pace

`pace.rs`. The engine tells its device how long a frame is to be and waits for events: the beginning of a frame, which it only looks at, and the
turn of the picture, for which it does wait before each present. One clock stands for both. It ticks once in the length of a frame; an event happens
once a tick; and what has happened since the last wait is not waited for again: a frame that took too long goes on at once, and the ticks are counted
from there on. The engine's own time goes on by the length of a frame at least, however short the frame was, so none may be shorter: kept on the old
ticks, the frame after a long one was, and the game ran ahead of the clock on the wall (up to 6 % where frames take about as long as they should).
The engine's settings end at 60 a second: what is as short as that is as short as the player's frame rate (`LARP_FRAME_RATE`) says, and so is what
it still asks for after that was changed.

## Memory

`space.rs`. The engine has one address for processor and card, does arithmetic on it and stores it in views. So the card has the same space:
reserved buffers of 4 GiB, one every 2 GiB; card memory stands behind the 64 KiB granules that hold buffers, from the first buffer there until
six frames after the last one went (frames that count, see below). It is card memory the processor writes in place (`GPU_UPLOAD`, resizable BAR).

* **What the engine only writes lies in the card's memory. What it reads back lies in ordinary memory, with a copy on the card.** The processor
  needs 649 ns to read a word of the card's memory and 10 ns for one of its own; with the whole block of the frames' data (220 MiB: arena, frame
  heaps, the pool of materials' constants) on the card the game ran at 12 frames a second. So the first 120 MiB, which the engine only writes, are
  the card's, mapped, and the last 100 MiB behind them (three frame heaps, pools of transforms, the lasting data of what is placed in the world) are
  ordinary memory: one stretch for the processor, for the engine takes one address from another to get the card's.
* **The engine says when the card is to see the copied part** (`cached.rs`). On the console it is memory the processor keeps in its caches, which the
  card does not look into, so the engine has them written back over each stretch it is done with (`+0x4E4B670`, a loop of `clwb`, called from 33
  places: the frame heaps and the lasting data once a frame in a job (`+0x2678250`) the card waits for, single draws as they are described). That is
  where the bytes go to the card's copy: 17 MiB a frame on the street, nothing watched or guessed. Reading them over the bus instead cost the card 1.5 ms
  of a frame at 2560x1440 (lists of culled things, cables).
  The engine forgets one thing: `+0x35A3B80` says a draw's block is done and then writes the draw's record of 92 bytes behind it. The function that puts
  the draw into a batch says so again; the record of a draw that goes into none stays in the caches, from where it reaches the console's memory by itself,
  for the caches are small. We say it at the call (`draw_described`). `LARP_PC_RENDER_CACHED_CHECK=1` finds such things: it keeps what was said, and
  at each turn of the frame heaps looks whether what was written by the turn before has been said since, by whom how much, and now and then
  at all of the memory. What is left there are the links between the free pieces of the transforms' pools, which are the processor's own.
* **The frame heaps' turn does not overtake the copying** (`turns.rs`). With each frame the engine counts on (`+0x302810`), starts that job, and soon
  after turns the heaps (`+0x26784B0`: its variables name the memory of the frame after). The job reads the variables as it comes to each heap, and
  nothing keeps the turn from being first; on the console the job was over in time. Copying takes longer: 0.7 ms a frame, and 34 ms in a build with
  counters in every loop. There a job copied heaps that had just begun anew, the frame's own data never reached the card, and it drew with what two
  or three frames before had left: arms without skin for single frames, and in the strand hair's programs numbers of descriptors that are none, which
  lost the device (an MMU fault, always at the same instruction). So what is to be copied is written down at the count, a job takes the oldest frame
  that is left, the counts reach the card's queue in their order, and a turn that would use a heap again before it was copied waits for that or does
  it. `LARP_PC_RENDER_LATE_FRAMES=<ms>` has every job come so much later, to see that it does no harm.
* **The newest bytes win.** Of two that write a line back from a cache none can put old bytes over new ones; of two that copy, one can. The job copies the
  lasting data whole while threads go on with it, so it looks behind every 64 KiB whether somebody said meanwhile that a piece there is done, and
  copies those again.
* **The title's own memory is shown to the card only where somebody needs it** (`Space::show`, `Wants`). Some buffers are the processor's and the
  card's at once, without a word when one of them has written; those lie in the title's own memory, which the card reaches over the bus. So do the rows
  of a texture that the processor reads in place (`InPlace`), for as long as the engine has the texture. (Where the card has memory of its own from a
  buffer that is just gone, the rows wait for a later frame's end, 60 of them at the most: `rows for the processor lie where the card has memory of its
  own` in the log is what never got there.) And so does what is named by an address of
  which nobody said what lies there, or until when: rows for one copy, results of queries and clocks. The piece of 16 MiB around it is opened as a
  whole, but only the granules asked for are shown, and it is kept who needs them and which bytes were named.
* **Streamed memory is not.** Windows opens memory for the card by its address, and then reads the first byte of every page and writes it back (`pieces.rs`):
  what another thread wrote there in between is lost, and the page never goes back to Windows. So only pieces that were opened when they were new are
  shown. In streamed memory lie the dents of cars: the engine makes a mesh's vertices anew, in memory both processors use, when something hits it. They get
  a copy when the engine has filled them, like any other vertices (`Buffers::filled`). And a view of streamed memory that no buffer was announced for yet
  shows the place on the card where that will be. (Until 12-23 each such page was opened by its address. In the log that was "did not go back".)
  What still is says so in the log ("opened by their address"), with who asked.
* **A buffer of the card's alone takes their place** (`Space::hold`) unless a buffer that both use, or something named beside its bytes, lies in the same
  64 KiB. What was named within its bytes was this buffer, before the engine said so, or is gone: no two things lie at one address. The engine writes a
  buffer's views before it says that it made it; a view nobody has said anything about for 0.2 ms shows the title's memory until then
  (`Views::settle`), and when a buffer takes the place the views written before are written again (`Views::moved`).
* Until 12-23 the whole piece stayed shown for good: after a few changes of the lighting's settings its work buffers lay behind the bus, or partly nowhere,
  and the picture was blurred, dark, and took up to five times as long. The log's `space:` line counts what is named and which buffers lie with
  others; `LARP_PC_RENDER_SPACE=1` writes down each (`vtest\named_memory.py` reads that).
* **Memory goes back.** Granules are dealt out of heaps of 4 MiB, the first heaps first; one that nothing was in for 300 frames or five seconds
  goes back to the card (all but twelve), and at once when the card's memory is short. Places in the windows still show a heap's tiles after their buffers went, so before a heap goes those are pointed at
  nothing: they read as noughts, and no stray read finds memory that is somebody else's or nobody's. The field that structures for rays lie in
  does the same with blocks of 2 MiB (`field.rs`). (Until 12-22 nothing went back: at 2560x1440 a trip from the street to the beach left 3.5 GB of
  heaps for 1.4 GB of buffers and 1.6 GB for 0.2 GB of structures, the card's 12 GB ran over, and the game went at 3 to 5 frames a second.)
* **A frame counts only when the card is through with the older ones** (`ends.rs`). What lists used goes to others six frames after nobody wants it any
  more: granules, textures, views and their places, structures for rays, memory for the processor's copies. That is long enough while the engine waits
  for the card, which it lets fall two frames behind. But a loading screen goes by at four milliseconds a frame while another thread still fills a
  list; lists there took up to 58 ms, and six such frames are over in 25. So all these counters go on together (`Renderer::frame`), and only when the
  card is through with every list that was begun before the last three frames that counted (`Submission::through`, which pipelines go by as well). Until
  then a frame of the engine's changes nothing. After ten seconds in which no draw waited for its pipeline they go on all the same, and the log warns:
  there is a list that does not end. The log's line with the frames says how many did not count.
* **When there is not enough**, Windows puts some of it away into ordinary memory, and what it put away stays there for a while after there is
  room again. It begins with what counts least, and by itself Direct3D counts only what is made to be drawn to or written by programs for more than the
  rest ([Microsoft's page](https://learn.microsoft.com/en-us/windows/win32/direct3d12/residency)): structures for rays in a heap of ours went first, and the
  light then read them from there, at 3 frames a second. So those come above everything, then what a frame draws to or writes otherwise, with the engine's
  buffers beside it (`card::stays`, `stays_by`; the pictures the upscaler and frame generation get are as those a frame draws to), and the textures of the
  files are the first to go. Every five seconds the log says what lies on the card and beside it. (Fidelity-Hustler 4 and 5 had what programs write
  below the engine's buffers, lower than Direct3D has it by itself.)
* **The old pictures go before the new ones come.** After a change of some settings the engine gives up 2 GB of pictures and makes as much in one
  frame. A texture that is given up otherwise waits for six frames to pass; both sets were more than the card had, and who went through such
  settings quickly had one more with each, until there was no memory at all. The engine puts the new ones into the memory of the old ones: so when it
  makes their *objects*, neither the card nor anybody who records for it uses the old ones. That is the moment (`Textures::make_room`, from
  `Hears::made`): when 256 MiB are waiting, the renderer sees to it that no list of its own is begun that the card is not through with
  (`Submission::still`; none can be begun meanwhile), takes the old ones out of every view (the engine's tables have records of them for longer) and
  lets them go. It takes a millisecond to come to that. If it does not in 20, the frames pass as before. A texture somebody still holds waits too.
  The log tells of both (`pictures anew: …`). When a list first *uses* a new one it is too late for this: others are begun by then, and may have
  copies of views of the old. Doing it there lost the card after eighteen changes.
* **One change at a time.** The next change of a setting goes to the engine when less than 512 MiB of the pictures before are left to go
  (`settings::asked`).
* **Nobody waits for memory.** Memory of the card that the processor sees takes 0.35 ms for each MiB to make and 0.25 ms to give back, whatever
  the size of the heap (a heap only the card sees: 0.2 ms). So a thread keeps 32 MiB ready and gives back what is not needed (`Space::work`).
  Putting tiles behind addresses is work of a queue, done 0.1 ms later (`mapper.rs`). The processor needs none of it: it writes through the
  heap's own address. The card's queues wait for it before the next list, on the card, if it is not done yet (`Submission::run`).
* **What is to be mapped goes to that queue in one go.** One call and its signal take 40 to 60 us, for one tile or a hundred, and until 12-23 each buffer had
  its own, under the lock all others wait at: when a street came into sight, 283 of them took 12 ms of a frame of 38. Now it is only written down, and a thread
  that does nothing else takes it to the queue a moment later, or whoever submits lists before that. Of a place that was asked for twice the last counts.
* A buffer the processor fills is copied there when it is made and at each unlock (`buffers.rs`).
* Memory both read and write at any time is shown to the card where it lies (a placed cross-adapter buffer over it). That takes whole granules of
  64 KiB that Windows gave in one piece. The title commits its heap for both processors page by page, so for this mode it is laid out larger and
  committed in granules, and those the card sees are not given back (`system/memory.rs`).

**Never ask Windows about memory (`VirtualQuery`) on a path that runs in every frame.** It walks to the end of the region of the same kind: 136 us for
64 MiB, 2.1 ms for the title's gigabyte. One such question for each word a queue waits for, under a lock, brought the game from 50 to 10 frames a
second. `files::word` reads one without asking.

The programs name constants by an address below 2 GiB. Constants above get a second, short address that shows the same memory.

The space spans 47 bits; only stretches that hold something are reserved. A view must begin at a multiple of its element, counted from its buffer's
beginning. That is given by where the buffers begin for all elements but one: **texels of 12 bytes** (three floats). For those there are more windows
over the same memory, which begin one and two granules earlier (a granule is 4 more than a multiple of 12), so that one of the three fits any
address (`Space::on_twelve`). They are made on demand; the log counts their granules.

### Constants

A PC card takes constant buffers on multiples of 256 bytes, the console's on 16. So: constant buffers get memory on 256 when they are made
(`hooks.rs::constants_memory`); the pool of materials' constants hands out blocks on 256 (`pool.rs`, and see Sizes); where the engine asks its allocators for room
for constants of a frame, the number in its code that said 16 says 256 (`on256.rs`, 18 places); constants inside the files' memory are copied once and kept until their 64 KiB are written again (`kept.rs`, which tells by
`Space::stamp`). Whatever is left is copied for the list that uses it and counted (`beside`). Copies of constants that the card itself writes would go
stale; no such constants are copied since they lie on 256 from the start.

### Sizes

The engine has fixed sizes for what it keeps constants in, measured with 16 bytes from one to the next. With 256 they fill up faster, and nothing
of the engine's says so. **Whatever has a fixed size and holds constants has to be watched.**

* **The pool of materials' constants** had 18 MiB, of which the old path used 3 to 13. With blocks on 256 it ran full within four minutes, in
  one burst of 18,000 blocks as the camera came close to the player. The engine's own way of taking a block then answers with the address 16
  bytes before the pool and marks everything up to its cursor as taken for good. Now it has 64 MiB: the engine reads how large the parts of
  the frames' data are to be at one place (`+0xA943918`) and how they are shared out from a list of numbers in KiB (the eighth of the first
  argument of `+0xCC8170`); both are raised before it reads them, and the block, the pool, its map and the views of all that come out right by
  themselves. When it is full all the same, everybody gets the same spare piece at its beginning: a wrong colour, not a wrong write.
* **Pages of the frames' memory** (216 of 128 KiB): a thread that finds none sleeps a millisecond at a time until the card is done with the oldest
  one. A street takes 65 a frame. The log says how long threads waited.
* **The frame heaps** (draw records, transforms, lists of instances) stop the game when they run over; they hold no constants. The log has the
  most a frame used of each.
* **Memory for lists**: one object for a page, see Submission.

## Textures

`textures.rs`. A target, a depth texture or one that shaders write is a texture of ours, made from the engine's description in the PC's own layout
**when something is first done with it**: it is bound as a target, copied into, or a barrier of the engine's says that shaders write it next. The
engine makes 1,190 of them while it starts, 4 GB at 2560x1440 (on the console, too, their memory is dealt out up front); a frame works in 380 to 540, about half
of that. Views written before show nothing; `Views` notes them by the object, and `Views::born` writes them anew when the texture is made. A use
that is missed shows as something missing in the picture, never as a card that stops. The log counts the textures nothing was done with yet and
those of them that have a view for shaders to write. One of the game's files that is copied into becomes ours at its first copy, and begins as the
file's: what is not copied over stays.

A depth texture cannot be written by shaders on a PC. One the engine writes so has a twin for each plane (`Tex::twins`) in a plain format; it is copied
there before and back behind. The engine's formats 118, 119 and 120 are depth formats that are read as 32-bit, 16-bit and packed ones.
(The light classes depend on it: a program writes each block's class into a depth texture, and the lighting's draws test for "equal". Without the
twin whole blocks of 128 pixels stayed dark.)

### What the processor reads

The game's code reads a few textures the card draws (the exposure, what lies under the crosshair, a map's tiles). It lays exactly those out in plain rows
(word 11 of the description is `0x100`), one level and one slice; 68 at the beach. At the end of a frame in which the card wrote one, its rows
are copied to where the title expects them, over the bus into its own memory (`Tex::in_place`, `Recorder::rows_in_place`): 9 MB and 0.38 ms a frame. Items
of the engine's that read a level of any other texture are copied into a block of the title's when the engine asks (`copy_item`). The title reads
either a frame or more later, without a fence.

## The files' textures

`files.rs` (the books), `files_card.rs` (memory, textures, the queue that copies), `files_tiles.rs` (how a texture lies in its bytes).

The engine streams a texture's levels by itself: it decides which it wants, asks its storage queue for their bytes, and writes the views. The
functions in which it took, grew and gave back their memory are replaced for good (`engine/textures.rs`), so there is no console memory for
them on the PC: where the engine kept an address it has a **handle** (`handles.rs`), which they put where the engine's own
streaming put an address.

| | |
|---|---|
| whole | all levels from one on, read as one piece; a texture that gets finer gets a new handle |
| in place | grows and shrinks under the same handle, one read for the new levels, or one for each level and slice |
| loaded | came whole with its resource; the title's memory is free as soon as the handle is there |

A handle has a row of **changes**: the levels it is to have next. The way of one:

1. Its reads land in ordinary memory of ours (`Blocks`). Requests come in any order and may overlap; bytes are counted once.
2. The thread that brings a read's last byte finds the levels that lie whole in it and lays their tiles out in rows (`Read::lay`, about 2 GB/s for
   each thread), in buffers the card can read.
3. When all reads of a change are there, and it is the handle's oldest, it is completed: a texture for exactly these levels, filled with the rows
   and with the levels the older texture has. If a read failed, or levels in between never came, the older one stays. What is whole is never given
   up for something that is not.
4. The thread `pc-files` makes the texture and sends the copies to a **copy queue** of its own. When that has passed its fence, the slots that show
   the handle are written anew (`Shows::arrived`). No list of the frame waits for it, and no slot shows a texture that is not finished.

Such a texture is written by nobody once it can be seen. It lies in the layout COMMON for good: no barriers.

**Work that is done only once** must not find a texture that is still on its way. The engine copies tiles of a map out of a texture it has just
loaded, once, and lets go of it; on the console the bytes are there by then. A tile copied from nothing stays empty (a patch of the sea was
missing at the beach, in two visits of ten). So a slot says that something is coming (`Views::is_coming`), and a draw or dispatch that is about to
read it waits (`Views::bring`), up to 50 ms, for one that is on its way; never for one that is not there at all.
`LARP_PC_RENDER_LATE_FILES=<ms>` makes all of them late, to see what depends on it.

Whole textures nobody shows any more are kept by their name in the files and their first level, for as long as Windows says the card has room (1 GB is left
to everybody else), the oldest go first. When the engine wants one again nothing is read.

Memory comes in heaps of 64 MiB, dealt out in steps of 64 KiB; textures whose finest level has at most 64 KiB come from heaps of 4 MiB in steps of 4 KiB. The
first heap with room is taken, so that the last ones run empty and go. When the card is short of memory, and when many heaps have holes, the textures that are
left in the emptiest move together: each is copied into a new place, its slots change over, and the old one goes when the last list that read it
is done. (A trip into the rain went 824 MB over the card's memory before, 52 MB with it.)

**Nobody hands a slot what it is to show.** A slot hears "look again" and looks itself, under its own lock (`Shows::arrived`, `awaited`: they get a
function to ask, not an answer). Two threads that each carry an answer of their own time to a slot may arrive in the wrong order: the older one stood
there for good, and draws waited 50 ms for something that had come.

Textures of the game's that lie in its own memory at a plain address (about ten in a frame) are read from there by the same books: when the engine makes
an object there, when it closes a lock it wrote through, when its film player has a picture ready, and now and then, for what nobody says.

## Views

`views.rs`. The engine names a view by its number in one heap of its own; slot `n` of the card's heap is view `n`, written when the engine writes
the view's record. Programs read a table of words, one for each entry: the slot, or the short address of constants. The words of all persistent
views lie in the engine's order, so its ready tables need no copy at all. A table the engine puts together for a draw is a run of words of ours.

| slots | what |
|---|---|
| 0 .. 606,781 | the engine's persistent views |
| 606,782 | nothing (null) |
| 606,783 | the arena, raw |
| 606,784 .. +3 | tables, shifts, null, strides: the table every root signature has |
| behind | a ring for the views made for one draw |
| 999,967 .. +31 | nothing, for programs that write: one for each shape a program can name |

A raw view on the PC begins at a multiple of 16 bytes; the rest is a shift, which stands in the word of a table and in `t253`.

**Nothing to write is another thing than nothing to read.** A record says which of the two a view is and what is in it, and where there is nothing to show
the slot holds an empty view of that kind (`Views::nothing`). A program that names no entry, or one without a record, gets the one for its shape
(`drops`). What a card does with an empty view to read where a program writes nobody says: some of the RTX 50 series were lost by it in Fidelity.

### Records

The engine keeps a record of 32 bytes for each view and has its device write it (`Writer`). Ours (`records.rs`) are a tag, the kind of view, and all
that a view needs, with nothing to look up elsewhere. Copies of a record are as good as the record. The functions in place of the title's
streaming write views of handles without a device; they come to the same `Writer` (`pc_interop::own_views`).

**A record outlives what it is of.** The engine keeps copies in its ready tables and never says that one is old. On the console such a record shows whatever
is in the memory by then, which does no harm. Ours name the object, whose address is used again, so a record says which of the objects at that address it
means (`resources::Name`: 16 bits that count them). One that is gone shows nothing. (When a setting makes the engine set up its pictures anew, some
2,300 records of that kind are read in a second. Before they had the count, one of a stencil came upon a buffer, and the card's device was gone.)

**No view reaches the card that it could not make**, for it answers with the loss of the device: a texture is asked for its dimensions, levels, slices and
formats first (`Tex::view`, `Tex::target_view`, for the files' textures `files_card.rs`), and the card for the formats it reads buffers in.

**Places of single views go back late** (`given_back.rs`). The engine takes them from a list of free places and gives one back while lists that read it are
still on their way; on the console a counter of the queue holds it. Ours keeps what was given back for as many frames as the card may be behind and
then puts it on the engine's list: 1.3 million in five and a half minutes of driving between two places, at most 38,330 held at a time.

### Copies of records

**A persistent view is always in the slot with its place's number.** Many programs index the heap by such numbers out of the game's data, so nothing may
stand elsewhere, and nothing else may stand there.

The engine fills its ready tables with copies of persistent records. A place of a table need not have a view of its own then: it may **borrow** the slot of
the place it was copied from (`places.rs`). But the engine also makes views in one scratch place, copies them and uses the scratch place again. So a
borrower keeps to the slot only for as long as the view in it is made from the very words the borrower holds; it gets a view of its own before the
lender's slot is written with other words. Nobody borrows from a place that changed within the last 120 frames. (Without this rule a table named
whatever the scratch place held last: the sky's light came out orange.)

## Barriers

`layouts.rs`. Every texture is in the layout `COMMON` at both ends of every list of ours. In a list, three things leave it: what shaders write
(the engine says so by its barriers and by first uses), targets while they are bound, and depth. A barrier of memory waits for everything before it.
A texture's change of layout names exactly what is done in the layout it is written in (`Layout::uses`): with "anything by anybody" on both
sides such a change costs the card 2.6 us, with the use named 0.5 us, whatever else is in the call (`barriers_cost.rs` measures it). With 2,000 to
3,000 changes a frame that was 1 to 1.6 ms.

One barrier is not the engine's (`far_windows.rs`). In its picture every window far away is lit, and bright, until draws by an indirect draw's numbers give each
the light it should have. The dispatches in front of them (`a1f6cdf8874960a9`) write those numbers and the list of the windows, and the engine lets nothing wait for
that. A card that has not finished them draws nothing, or not all: towers with every window white, for a frame or for long. NVIDIA's cards seem to wait there by
themselves. In front of the first draw with `a09dcf112c9345a7` behind such dispatches, and the first of each list, there is a barrier that names what those draws read: in VODKA, on an
RX 9070 XT, every window was white in 160 of 161 frames without it and in none of 1,158 with it, while one for anything by anybody behind the dispatches
changed nothing (its issue 3340). It is Obuk0's and BUZZARDGTA's (pull request 4360 there). `LARP_WINDOW_FENCE=0` leaves it out. Here nobody has seen it in the game yet.

## The recorder

`recorder.rs`: one for each context of the engine. It opens a list at the first command, compares the context with what the list has, and sets
what differs. A draw waits for a pipeline that is not made yet, up to a minute (`LARP_PC_RENDER_WAIT=0` leaves it out instead): the engine draws
many things once and keeps the result, and a draw that is left out is missing for good. (With five seconds that happened where many were new at once.)
The engine's own watchdog, which ends the game after 30 seconds without a frame, is told meanwhile (`engine/watchdog.rs`). What cannot be drawn is counted by reason, and the first of
each reason is logged.

The recorders of the engine's threads share no counts: each has its own and hands them in when a list ends. Adding to a shared one from eight threads
at each draw cost a third of the frame.

Corner cases that are the console's: rectangles are three corners (`Rectangles`), fans and quads use the engine's own index buffers, a part of
each quad of pixels is drawn by the program's own form for it (stage `Quad`).

### Dispatches in parts

The console runs as many groups in a row as it is told. Direct3D promises 65,535 in each direction; what a driver does with more is its own affair. The
engine counts many of its groups on the card, and with its finest light they are more: Fidelity counted 128,832 for the rays of the screen's probes at
3440x1440 with DLSS (Ultra Quality), and eight for each 16 x 16 pixels gather the light, 115,200 at 2560x1440. What does not run keeps the light of former frames.

`parts.rs` has the 27 programs that can want more, and how many groups each has at the most with a picture as large as the output. A small program of ours
(`shaders/parts.hlsl`) reads the engine's numbers just before such a dispatch and writes them as records of at most 65,535 each; the dispatch runs once for
every record, and the last ones mostly have nothing to do. What is more than all of them hold does not run: numbers nobody wrote keep a card at work until
Windows takes it for hung. The program hears in a word of its own which group is the first of its part
(`Source::FirstGroupX`); the pack's add it to their group's number (all 55 of a sample that use that number do). Numbers that come in the call are cut
the same way, without the card. A program without that word runs as it is told.

The shadows of lamps are the ones without an end of their own: their rays, and what smooths them, go in a group for each 8 x 8 pixels *and each lamp that shines
there*. Two lamps that shine on the whole picture are past 65,535 at 2560x1440. There is room for eight. (Until 12-24 two of these programs were in the list,
with room for one lamp, and all the rest went into the last part, or into the only one: at 2560x1440 that was one dispatch as large as the engine's number.)
The most groups each program was ever asked for is in the log ("the most groups the card was asked for at once") and in the message about a card that stopped.

## Pipelines before play

The engine creates every pipeline it has while it starts, some 84,000, and never says which it will draw with; it draws with a few thousand. The first
compile of a pipeline takes the driver 100 to 400 ms, and with `LARP_PC_RENDER_WAIT` a draw stands still that long: the first visit to a place
stuttered for half a minute. So, as other games of the PC do it, everything is compiled before play and kept:

* **`compiled.rs`: what the driver made** (its "cached blob") is kept in `pipelines/pc/` of the cache folder: `pipelines-2.bin` with the blobs one
  behind the other, `pipelines-2.list` with a line of 48 bytes for each. Both only grow, a blob first and its line behind it, so breaking off costs one
  pipeline at the most. They begin with the card, the driver's version and the build of Direct3D (the program's own, `D3D12\D3D12Core.dll`; what
  one build kept another refuses, Windows' own too): with another one both begin anew. The name of a blob is made of the
  pipeline's description, its root signature and the digests of both programs, so a changed program makes only its own pipelines compile again.
  A version of ours that changes nearly all of them, as Fidelity-Hustler 4 did, has files of its own, called after `compiled::TAG`: two versions with the
  same files would take each other's for those of another card, empty them at every change between the two, and play with nothing compiled. Plain Hustler
  and all versions up to 4 call theirs `pipelines.bin` and `pipelines.list`. What version 4 kept is as good now and gets the new names (or is copied,
  if somebody has it open so that it cannot be moved; the list last, for without it there is nothing). What is older goes, 2.5 GB of it. But an older version may still be played from another folder, and would have to compile everything once more. So its files are left to it, and
  those of version 4 copied, unless the `ready-<number>.bin` (see below) say that an older version was finished here and nowhere else. They are left only while
  7 GB of the disk are free, 2 and the 5 that compiling writes (3 of ours, 1 of Windows', 1 of the driver's own, by players' logs), and only for this card and
  driver: with another one an older version would empty them itself. All of this happens before a start looks at the room there is, for with less than 2 GB
  free on the disk nothing is compiled before play or kept.
  A blob the driver refuses is counted and made anew. From disk a pipeline takes about a millisecond, but only if its other half is there, too:
* **The other half is with Windows.** The blob has the first half of the compiler's work, five sixths of it. The code the card runs is the second. The driver
  gives that to Windows, which keeps it in a folder that belongs to the path of the program (`D3DSCache\<number>` in the user's `AppData\Local`), and
  no call says whether it has one. Where it is missing, a pipeline with a blob takes 14 ms in the middle and up to 660, and for each the driver's own threads
  ("D3D Background Thread") go on for 0.28 s behind the game's back. So `finished.rs` writes down the names of those that were made in a program at this
  path (`finished-<number>.bin`, beside the blobs). It begins with the time Windows' file was made: if somebody empties the folder, as Windows
  offers when it tidies up, there is another file afterwards, and nothing counts as finished. (Up to Fidelity-Hustler 2, Windows' file was switched off
  together with the driver's own where Windows is set up for developers, and the names were written down all the same. None of those lists counts any
  more.)
* **And Windows' file is not always at hand.** It is a database that every lookup of the driver's goes through. While the game runs the driver compiles some
  programs again by what it saw of them, and puts them in there; once a minute or so Windows works 4 MB of its journal into the file, which takes 60 to 90 ms on
  this PC's disk, and whoever looks for a program meanwhile waits that long (`D3DSCache.dll` holds a lock; seen in the stacks of the long frames of 12-23). In
  22 minutes of driving this made nearly all of the longest frames. Seven of ten programs made in that time had been drawn with before and were only not
  there. So all of those are made at the start, and stay (below). For one a draw waited 20 ms and more for, the log says how much of that its thread was at
  work: next to nothing means that it stood at that lock.

  What was tried with 568 pipelines that had been drawn with, on one thread, each time in a program at a path the driver had never seen
  (`trial.rs`, 12-23, driver 621.47):

  | | made in | the driver's own threads |
  |---|---|---|
  | with our blobs | 27.5 s | 160 s |
  | the same program started again | 0.9 s | 1.4 s |
  | with blobs taken anew when the driver was through | 26.9 s | 157 s |
  | from a library of Direct3D's (`ID3D12PipelineLibrary`) | 26.9 s | 157 s |
  | started again without the driver's own file (`NVIDIA\DXCache`) | 0.9 s | 1.4 s |
  | started again without Windows' folder | 27.3 s | 158 s |
  | started again without blobs | 118.5 s | 1.3 s |
* **`ahead.rs`: what was drawn with** is written down in `drawn.bin` when a draw first wants it, and every two minutes which of them were drawn with
  since. The next start makes them, three quarters of what may stay (below), behind what draws wait for: what was drawn with last first, because that is
  where the player goes on.
  (The lists of the last minutes begin so that a version that does not know them passes over them. When there is too much of them, a start writes the
  file anew in the order they say.)
* **Not all stay.** The driver has 0.3 to 0.5 MB of ordinary memory for a state, none of the card's. The engine's 84,000 are out of the question, and all
  that was ever drawn with grows with every hour of play. So 4,096 stay at the most, 8,192 on a PC with 32 GB and 16,384 on one with more
  (`LARP_PC_RENDER_PIPELINES=<n>`): once a second
  (`Pipelines::turn`, the thread `pc-pipelines`) those nobody wanted for longest go, but none that a draw wanted within the last minute. When a
  draw wants one again it is made from disk, in two thousandths of a second. The driver does not give the memory back to Windows, but takes it for the
  next ones: 4,454 pipelines made one after the other took 1.1 GB when 1,000 could stay, and all of them together 2.0 (`ahead.rs` has the test that
  measures it).
  * A draw first notes the turn in the pipeline and then looks for its state; who takes the state away takes it first and looks at the note then. So one
    of the two always sees the other. A draw that finds none asks for it behind the same lock the state is taken away under.
  * A list does not hold on to the states set in it. One that was taken away goes when the card is through with all lists begun before that
    (`Submission::through`).
* **`prepare.rs`: the step before play.** What is kept is of use to one driver only, so a first start and every new driver leave nothing. The start then has
  everything compiled that the engine is known to create, and shows a window (`panels/waiting.rs`): how far it is, how long that takes, and "Play now" for
  whoever does not want to wait. What is done by then stays, and the next start goes on there.
  * Whether something is missing takes two seconds to find out (the lists have 111,000 pipelines, and each asks for its programs in the pack). From a hard
    disk it was 36, so the pack is read ahead there, in order: 6. Once nothing is missing, `ready-<number>.bin` says so (a number for each path the program
    was started from), with a name made of the card, its driver, the build of Direct3D, the pack and the lists, how long the list of what is kept was, and
    which file Windows had its half in. With that a start looks at six files. (The list has to be this card's and driver's still. The first start after an
    update from version 4 looks once: the older file speaks of the older list.)
  * Another process compiles: this program once more, from the same place, because of Windows' half. So what the compiler takes of memory goes with it. It
    runs below normal priority, on all of the processor's threads but two, and on fewer where memory is short: one for each 512 MiB that are free, four at the
    least. What found no memory all the same is asked for once more, one after another, when the others are through; what finds none then either is tried
    with the pack's programs where it has Fidelity's (NVIDIA's driver says the same of a program it does not take), and else left to the game. If none of them came
    through and there still is no memory, or if the card is gone, the step is not done, and the next start goes on. The two share a page of memory: how many are done of how many, whether the game
    wants to begin, and at the end which files the driver and Windows have something of it in. If the game goes, the other one does, too, and one that
    gives no sign of life for two minutes before it has said how much there is to do is ended.
  * How far it is goes by what is left to do and not by how many: a pipeline whose two programs the driver has just had takes it 3 ms, the first of a pair
    220 on average and one of the large programs of compute 15 seconds. The driver's time goes with the length of a program's code
    (`Pipelines::work`: so many milliseconds for each KiB, by kind), and what is expected this way was within 5 % of what it took.
  * With less than a minute of one thread's work missing there is no window, unless it takes longer than six seconds. What this PC's own list has (below)
    is compiled beside the game, a few after each run.
  * The window stays until the game's own is in front: otherwise Windows gives the foreground to another program, and the game begins behind that one.
  * `LARP_PC_RENDER_COMPILE=<threads>` (1: all of the processor's but two) starts a process that only does this and ends, by hand as well.
    `LARP_PC_RENDER_PREPARE=0`: the start does not look.

  Known is what this PC saw (`created-pipelines.bin`, which grows with every run) and what any run saw (`<name of the pack>.pipelines` beside
  the pack, in the same format). It takes both: the engine makes nearly all of its pipelines while it starts, but some only where it needs
  them. A trip over the whole map met seven that a list of 83,600 did not have; the lists of four caches together have 99,168. In order of how much
  they are wanted: what was drawn with, what shares its programs, the rest, and at last the forms with the quad mask (what fades in or out is drawn with
  those) of every kind that was ever drawn with it, and of the world's passes (`ahead::WORLD`) also when nothing was drawn yet. Among those that are wanted alike, first one of each pair of programs, the largest first, and then all
  the others, which cost next to nothing by then; so no long one is left for the end, when only a few threads would have something to do. All 99,162 took
  8.5 minutes with 14 threads (on a Ryzen 7800X3D, 12-23), 3.2 GB of memory at the most and 2.2 GB on disk; breaking off and beginning again is fine.
  Six cannot be made: a pixel program without a plain form. Where the blobs are there and only Windows' half is missing (the program lies somewhere else
  now, or the folder was emptied), 111,426 took 2.9 minutes and 1.0 GB in Windows' folder.

  Making only what is likely to be drawn with is no way out: of 368 pipelines that a drive through the city met for the first time, 120 stood among the
  first 16,000 of that order and 139 among the first 64,000.

The driver keeps something of its own besides, in files that belong to the path of the program, too (`NVIDIA\DXCache`). It can be told not to
(`ShaderCacheControl`) only where Windows is set up for developers; the start's line says which (`driver.rs`). That call must name the driver's own file
alone (`IMPLICIT_DRIVER_MANAGED`): with `IMPLICIT_D3D_CACHE_FOR_DRIVER` beside it Windows keeps nothing either. The driver opens its file at the first pipeline it has
to compile itself, and reads it whole. With one of 4 GB, which is what compiling everything once left, the game stood still for 2.3 seconds in the
middle of play and had 3.6 GB less memory from then on; and it is of no use to us, as the table says. Hence:

* the process that compiles says at its end which files these are, and the game deletes them before the driver has opened them there;
* at every start the driver gets a small program to compile that it cannot know (`driver::wake`), so what it loads and opens, it does then.

`LARP_PC_RENDER_KEEP=0` does without all of this.

**What a start costs can be tried** (`trial.rs`): with `LARP_PC_RENDER_TRY=<folder>` the process of `LARP_PC_RENDER_COMPILE` makes pipelines as a run does
instead, and writes how long each took into `trial.csv` there, and what it could keep of them into `trial.kept`. `_MOST=<n>`: so many of those drawn with
(1,000); `_PART=<from>-<to>`: of the step's whole order, on all threads; `_FROM=<trial.kept>`: with the blobs of another trial (an empty file: with none);
`_LIBRARY=write` or a file: with a library of Direct3D's; `_WAITS=0`: ends without waiting for the driver's own threads. It says nothing true about a first
time in a program at a path that was there before.

### Samplers in programs

Most of the game's programs have samplers of their own ("static" ones, in the root signature). NVIDIA's driver has a table of all different ones, in the
order it hears of them, and what it compiles has their places in that table in it. So has what we keep, and the driver takes it in the next run
whatever the places are then: the pipeline reads through other samplers, and neither an error nor the log says so. (Seen as few colours and
blotches on faces: the table the last pass looks colours up in was read without mixing. The driver's own files do not have this mistake.)

Hence `sampler_places.rs`: the 27 samplers of the game's 27,649 programs are named to the driver before anything else is made with the device, always in
one order, and stay; after them the four that those of two to eight samples become, for these read with 16 (`samplers.rs`, `LARP_ANISO`). **The list may
only grow at its end.** A pipeline with a sampler that is not in it is not kept. And because somebody else may have been first, an overlay or a mod, one
program is kept with the others (`places-31.bin`) that reads through all of them and has to read what it should; if it does not, the kept pipelines are
left alone in this run, and the log says why. That takes 5 ms.

### Constants at rows the driver knows

The tool that made the pack took constants out of the engine's tables: such a buffer is bound by its address (`b128, space1` and on), and the program reads it at a
row that is written in its code. In the programs of a graphics pipeline NVIDIA's driver gives old values for some of those reads, what stood there for another draw
(seen elsewhere with drivers 566 to 621 on generations 20 to 50; VODKA's pull requests 3213 and 3894 are about it). Then leaves, clothes, textures, windows or
lamps look like something else for a frame, or are gone. Where the driver cannot tell the row as it compiles the program, the value is always right.
6,823 of the pack's 8,546 pixel programs read such rows, 707 of 6,701 mesh programs and 470 of 1,172 vertex programs. They are in 65,201 of the 96,480
graphics pipelines. Those that Fidelity's translator makes have one such read each: the nought that is added to the rows of their own words.

Finished programs can be changed that much, and `rows.rs` does it with the pack's and with Fidelity's on their way to the driver. A program gets a nought the
driver cannot work out, and every row that is written in the code has it added:

* A word of the program's own is read first. The nought is that word, but only if it is one of two certain numbers (`0x6e593c4b`, `0x7ffaa956`), which no such
  word ever is; otherwise it is 0. So it is right even if the driver gives an old value for the word itself, as it does. The tool has a nought of its own for its
  programs' words, which is not safe from that; this one stands in its place, too.
* Nothing else of the code changes. The bitcode is read and written as LLVM 3.7 has it. What is not known there is refused, and such a program stays as the pack has
  it; the log says which. None of the 1,509 programs of a sample is, Microsoft's validator takes all of them, and without the new steps they are the old ones, line for
  line. It takes 0.4 ms for a program.
* Pipelines with such a program have other names among the kept ones, so **they are compiled once more, before play, at the first start with this**: nearly all of the
  graphics pipelines.
* If the card refuses a pipeline with a program changed like that, it is made as the pack has it, and the log says so.

It is for NVIDIA's cards alone, and for drawing alone: compute programs stay as they are. `LARP_STEADY_CONSTANTS=0` leaves all of them alone, `1` does it with every card.

### More than 65,536 light probes

GI Ultra has a light probe for each 8 x 8 pixels that are drawn, with 128 rays each. Two programs list the rays, one before they are traced and one behind that, each ray as
a word: `ray << 16 | probe`. The pack has 346 programs that take such words apart: those that trace, the one for rays that hit nothing, and one for each material a ray can
hit. The game was made for a probe for each 16 x 16 pixels, which are never as many as 65,536. With Ultra there are 77,400 at 3440x1440 without an upscaler, 76,960 at
3840x2160 with DLSS's Ultra Quality and 129,600 without. What was behind the 65,536th was taken for the first ones, and the lower edge of the picture stayed dark. (The pack's
own programs were worked out step by step on made-up rays, not on a card: at 3440x1440 the lowest 216 lines got nothing, at 2560x1440 every line had its light.)

`rows/probe_words.rs` changes all 348 on the way from the pack to the driver, the way `rows.rs` does it above; the form is Fidelity's (`larp-shader`, `emit/probe_words.rs`):

* A probe behind the 65,536th is written as `1 << 31 | ray << 20 | probe`. All others stay as they are, so a picture with fewer probes is the same as before.
* Whoever reads such a word asks for bit 31 first. No other list these programs read has it set: the words of the others are pixels, `x | y << 16`.
* One program that did not know the other form would put light in wrong places. So it is all of them or none: the pack has to have each of the 348, as long as it is known
  here, or the log says that there is light for 65,536 probes and no more.
* What traces is Fidelity's mostly, and knows both forms by itself.

It is for every card. The 348 are compiled once more at the first start with this. `LARP_PROBE_WORDS=0` leaves them as the pack has them. Not seen in the game yet.

One thing is open, here as in Fidelity. A pass behind the traces has a group for each 32 rays of its kind (`CS_GenerateShaderBinOffsets`, `8dd8d739047fe557`), and the one
for rays that hit nothing wants more than 65,535 where more than two million rays end in the sky; 3440x1440 without an upscaler has up to 9.9 million. It is not cut
("Dispatches in parts"), because the pack's program takes its group's number as it is. Many cards run more groups in a row than Direct3D promises: `Max1DDispatchSize` says
how many. If the lower edge is still too dark under an open sky, this is the first thing to think of.

### No view behind the end of the heap

A program finds most of its views by a number the engine wrote for the console: 27 bits of a word in some buffer. So the number can be anything up to 134 million where that
buffer is not filled yet, or is something else by now. The heap has 1,000,000 places, the most cards take, and Direct3D does not say what a card does with a
number behind it. In regular Fidelity cards of NVIDIA's hung by it, and an RX 7900 XT was gone on the way into the world, at place 16,777,088. All that its translator makes asks first
since then. The pack's programs did not: of 227,813 places in them where a view is looked for, 9,000 or so were limited.

`rows/view_numbers.rs` puts that question into the finished programs, on the way from the pack to the driver, the way `rows.rs` does it above:

* Behind the step that gives a number stand two more: is it below 999,999, and if not, 999,999 in its place. That is the heap's last place, which shows nothing
  (see "Views"). Where the program writes, it is the empty place of the kind it writes (`views::drops`).
* A number in the code and one with too few bits to reach that far stay as they are, and a program that looks for no view by number is not touched.
* All 1,697 programs of a sample take it; without the new steps they are the old ones, line for line, and Microsoft's validator says the same of both.
* The compiler of AMD's driver falls over a program that asks for the size of a buffer by the handle it reads the buffer by, if that handle is not said to differ from lane
  to lane, and takes the game with it: seen in regular Fidelity on an RX 9060 XT, 9070 and 9070 XT. 36 programs of the sample have that form. With a card of AMD's such a
  question gets a handle of its own here, which is said to. Other cards get none of this.
* It is for every card and every stage. Nearly all pipelines have such a program, so **they are compiled once more, before play, at the first start with this**.

`LARP_VIEW_LIMIT=0` leaves the programs as they are. Not seen in the game yet.

### How fine textures are under DLSS

The engine gives a sampler two numbers that are added to the level it reads. The second is nought but for the materials' samplers under an upscaler, where it
is log2(drawn / shown) - 1: one level finer than the screen can show, for DLSS to put together over some frames. A tight pattern does not always survive
that. The weave of a shirt becomes dark curved lines, and Ray Reconstruction shows more of them than Super Resolution does.

F10's "Texture sharpness" (page Upscaling; `LARP_TEXTURE_BIAS`; made for Fidelity) takes some of that second number back: half a level, a whole one
(`nyquist`, which is what the screen can show), or all of it. `sharp`, the game's own, is what it is without. A sampler's record keeps both numbers
(`samplers.rs`), so a change makes those samplers again with the next frame (`Views::softens`), and no other. The samplers in programs have no such number,
and stay. The log names each pair of numbers the engine gives, once.

### Blocks of four

A card finds out by itself how coarse a texture is to be read: from how far apart the places are that the four pixels of a block of two by two read. Many of
the game's pixel programs read one for some pixels only, where a road fades from one layer into the next, for one. On the console all four of a block come
along to such a read. In the pack's programs those that have no use for it stay away, so the card goes by places nobody worked out and takes another level: dark
specks on roads in the sun. (A few programs hand a number to the pixel beside them the same way, and lose it.) Fidelity's translator brings the four together.
The pack's programs are finished, and where their branches go cannot be changed in them.

So Fidelity's are drawn with in their place (`fidelity/blocks.rs`), after version 5 on every PC; up to then that was an option, off by default. Of the 8,500 or so pixel
programs the engine hands over it concerns 4,699, by the logs of three players who had it on. What theirs cost against the pack's is not known yet.

* Two threads that let everything else go first look at each pixel program the engine makes a pipeline of, translate those that read this way, and keep them in
  `pipelines/pc/fidelity/blocks`, a file each. The log says how far they are.
* **These are drawn with from the next start on**, not at once. All pipelines there are were compiled before play, with the pack's, and compiling them again
  would be the first visit to every place once more. That next start compiles what is new, before play: 6,468 pipelines in five and a half minutes on an i5-13600K, which
  took 900 MB more on the drive.
* A program stays the pack's if it cannot be translated, or needs nothing. A list (`stay.bin`) has those, so nobody looks twice. When the translator, its
  switches or the card are others, all of it is made anew.

`LARP_TEXTURE_DETAIL_FIX=0` leaves all of them the pack's, to compare; the next start compiles for that, too.

### Blocks of the sun's shadow

Before the sun's shadow is traced, two programs sort the picture into blocks of 16 x 16 pixels (`2f03a2df10503cef`, `9991e29feaa26e3e`): which are lit with all they have,
which are dark, and which have an edge in them. Rays go to the last kind alone, so a lit block that is taken for a dark one is a dark square on a sunny road. The pack has
both in a second form, which it has of no other compute program:

* The usual one has constants and buffers bound by their addresses. VODKA's translator, which writes such programs, had dark squares from these two, on NVIDIA's cards and on
  AMD's, and has not had them since they run in the other form (its pull requests 2565 and 2571). A player of this branch had them on an RTX 4070, with Fidelity's programs
  switched off as well.
* The other one finds everything by the words of the engine's tables. It reads the same 33 and 105 words of the same buffers, and the same textures as often; only the way to
  them is another. `sun_tiles.rs` has it run in the place of the usual one, with its own bindings, for every card.

What goes wrong in the usual form is not known, there or here. Two things it has and the other has not: it reads constants at rows the driver knows (see above), and a buffer
bound by its address has no end, so what lies behind a short one is read where nought is meant.

**Without rays for the sun's shadow** the same two sort the blocks for shadows from shadow maps, and then the other form is not enough. Two players had sunlit road come out
dark, the one of the RTX 4070 again, with version 4: right around the car or the character, dark in whole blocks behind that, and lit again far away. Before the second program puts a
block into a list it has a quick look, for blocks outside the nearest shadow map: is the ground there farther from the sun than the farthest thing in a small copy of the
shadow maps? Then it is in the shadow anyway, is in no list, and stays as dark as the picture was cleared. Five programs make the small copy (`07f451a14b13fecb`,
`3a56bc8c4389a473`, `4e5d5eee2aaffd68`, `c5bb7c82b9ca98cd`, `52a86f2c41d1882b`), and with some PCs it has to be wrong. LarpCity's issue 4979 has the same picture on a Mac, and counted: 1,053
blocks of 2,040 in lists with the look, 2,040 without, and the shadows that are there the same. Why the copy is wrong is not known, there or here; read line by line, the five do
what they should.

In a picture of the second player's the light on the road beside the character's outline is right, where a block is in a list for something near, and every block around it is dark. So
the shadow maps are right there, and the small copy is as if there were nothing in it at all. Both players say that it went away after they had run about for a while.

The look saves work and does nothing else, so `rows/every_block.rs` leaves it out: the question for the engine's bit that asks for it gets a no, which is one step of the program.
Blocks that are wholly in the shadow are worked out like the others then. It is for every card. The program is compiled once more at the first start with this.

Others go by the copy too: the programs that work the shadows out of these lists leave the wide, soft edge out where it says that nothing is near one. Where it is empty, light and dark
are right, and edges are harder than they should be. That is as it was: it needs a copy that is right. So `play.log` says what is in it (`sun_copy.rs`): at the first time, some times in the
first two minutes and once a minute after that, its levels are copied for the processor, and a thread of its own looks at them. There is a line at the first time and whenever something else
is wrong with it, and the last one stands with the counts:

    the small copy of the sun's shadow maps 5 s after the first: tex812, 256x1024 with 8 levels in format 34; the engine goes by it; the five programs that make it ran 0/0/0/0/0 frames
    before, 0 of their views showed something else then (0 ever); map 1 from 0.0131 to 1.0000, nothing in 0/0/0/0/0/0/0/0% by level; map 2 ...

`HAS NOT BEEN MADE`: nobody said that something is done with the texture, so its views show nothing. `DO NOT WRITE INTO IT`: the one that is read is not among those the five wrote. A view
that showed something else: what the engine's record names is there, and our slot for it has another texture or none. "Nothing" is a farthest of nought, which no map has where it was drawn.

`LARP_SUN_TILES=0` has both in the usual form, with the look. The log says at the start which it is. Not seen in the game with this renderer yet.

### When the card refuses one of Fidelity's

Where no pipeline can be made with a program of Fidelity's, the same one is tried with the pack's. If the card takes that, the draw has it, the
program is the pack's from then on, in later runs too (`.refused` in the folder), and the log says which it was and why. If it does not take that either, no
program is to blame. (`Shared::instead` in `pipelines.rs`.)

## Structures for rays

On the console the engine builds these with programs of its own, in the console's format. Ours are the card's: `rays.rs` (memory and what is in it),
`structures.rs` (the builds), `hooks_rays.rs` (the engine's fifteen places: memory, sizes, release, files' structures, and the build, copy and unpack
functions of both kinds of contexts), `shaders/rays.hlsl`.

* **Memory.** The engine asks for memory for a structure and gets an address of a reserved buffer of ours (4 GiB, filled as it is dealt out). It is
  the card's own address, so the engine's instance descriptions and views name the right structure without any translation. Sizes come from the
  driver.
* **The engine's arena.** Structures that change each frame lie in one stretch the engine deals out itself; it gets a stretch of the same buffer.
* **Structures of the game's files** are in the console's format. What we build comes from the geometry the file's record names, at the time the
  engine asks for the copy.
* **Packed geometry.** Triangles packed by the console's tool and positions of 8 bytes are unpacked on the card before the build
  (`triangles`, `corners` of `rays.hlsl`).
* **Corners.** One program (reflections) also looks up where the corners of the triangle lie that a ray hit. Each structure of triangles has them
  in a pool (`u254`), and a top level has a list, one word for each instance, of where (`u248`, `u249`). The word is `all ones` where there is
  none: the program has a path for it.
* **Traced fast.** Rays go through a structure in every frame, and one of triangles that stays as it is, is built once. So it is built to be traced fast, also
  where the engine asks for a fast build or says nothing (`Rays::chosen`), unless it would take more memory than the engine was told; the engine hears the
  size of what it asked for. `LARP_RT_PREFER_STATIC_TRACE=0` builds it as the engine says. (Fidelity's, from larp-more-better.)
* **What is kept beside a structure of instances stays where it is.** A list that traces is told the place when it is recorded, which can be before the
  frame's build is. The engine asks once how large such a structure gets with the most instances it means to have: there is room for that many from the
  first build on (`Rays::most`).
* **The same corners are unpacked once.** Several geometries in a row are often of the same ones; within one call of the engine's they share what came out.
* **Smaller copies.** A finished size is written into the engine's own buffer for it; nought there means "not yet, ask again". On NVIDIA cards an update
  neither carries the flag for this nor asks for a size: the driver may hang.
* **What cannot be built** becomes an empty structure and is counted, so that rays come through.
* **An entry's address says nothing about which structure it is.** The engine keeps its entries (one a structure) in two pairs of hash tables and
  carries those in use over from one half to the other each frame, so the place an entry stood in belongs to somebody else soon after. What was not
  carried over goes on a list, and the function that works that list off is the only one that gives a structure of a file back. Ours are given back
  there and nowhere else (`hooks_rays.rs`). (Until 12-22 a structure was also given back when a new one came to the same entry: other builds
  got its memory while instances still named it, and in some runs a piece of far scenery stood over the street and kept the sky's light out.)
* **An address of a structure is one or the other.** An entry holds an address of the game's (a structure in a file's bytes) or one of ours, which is the card's,
  and nothing says which. Both kinds lie at some tens of GiB, and where the game's streamed memory reached into the numbers of ours, a file's structure
  there was taken for one of ours and never built: its building was missing for all rays ("a structure without memory of ours" in the log; in 2 of 36 logs,
  one from the start on, one when more than 4 GiB were streamed in). So the numbers of our 4 GiB are reserved in the program before the game takes its memory
  (`numbers.rs`; after Fidelity's `rt.rs`, `structure_buffer`).
* **Rays go only through what is there.** A table of the engine's names a structure by its address, and something else can lie there by the time a list is recorded:
  one of triangles, which a card that takes it for one of instances may never come back from. `Rays::traced` lets rays through a structure of instances and
  through nothing else; otherwise the program gets the empty one, and the log counts why. And what a structure of instances may name stays where it is: as
  long as rays go through one that was built before something was given back, that is not dealt out again (`Field::frame`). If more than 256 MiB wait for that
  (with the triangles that are kept beside them), or the card's memory is short, the old one is taken for empty until it is built again, and so is one that no rays went through for six frames
  of those that sent any, as soon as something goes that it may name. (Both after Fidelity's `rt.rs`. Until 12-24 anything that was built at the address was traced, and
  what was given back went after six frames.)
* **Lists of instances are cleaned** all the same, as a guard: a card's builder may never come back from an instance whose address is no structure.
  The build takes a copy of the list, in which `instances` of `rays.hlsl` has struck out (address 0) every instance whose structure is not a
  built one of ours or that lies nowhere. The list of places tells: `all ones` is "no structure here", one less is "a structure without
  corners". The copy also has only those flags of an instance that Direct3D has names for: the engine's can have two more (`0xC0`). It is marked when a structure is given back, and by the card itself behind a build (`Rays::word`): the processor records lists some
  frames before they run and in another order, and what it has recorded need not be there. (Until 12-24 the processor wrote both, and a structure of
  instances could be built with one the card had yet to build.) With the crash record on (`LARP_D3D12_DRED=1`) each such instance is counted with
  its reason: there should be none.
* **Addresses as numbers.** The 13 programs that trace also read their structure's address (they compare it to tell what a hit is in). The word
  comes out of the same view (`Source::Address`).
* **Structures a light names.** A light of the game's data can have a structure of its own: its record holds the number of a persistent view, and the
  programs of the lamps' shadows look that up in the heap. They trace it only if the list of shifts has `0x80` for the slot (`views::TRACEABLE`), and take
  every ray for a miss otherwise. `Views::structure` makes these views. The mark is the card's to write, right behind the build, and the processor writes
  it once more when no list is left that runs before that (`tops.rs`). It goes when the structure's memory is given back, and when nobody built the
  structure for four frames and any other was given back meanwhile, for that one may have been in it. Until 12-24 nothing
  wrote the mark and the slots showed nothing: such lights cast no shadows. In the first zip the processor wrote it when it recorded a build, some frames
  before the card came to it: with the shadows of lamps on "full" the card stopped for good at times, most often just after a world was loaded.

A program names a structure by a view in a table; it is bound as a root view (`t248` and on). `rt_pack.py` of the notes puts these rows into the
binding data. `LARP_PC_RENDER_RAYS=0` builds nothing: every structure is an empty one.

**Programs written by hand take a table's word as a view's number** wherever they do not read constants with it. The binding data has to
name those entries (`slot_views`), or the recorder hands out the short address the other programs understand as well, the program looks up
an empty view and reads zeros. Six of the 13 are such programs. (Until render-3.pack those rows were missing: every ray of the reflections and of the shadows that go with
them began at "not a number", which looks like glass that reflects nothing but sky.)
Which entries those are is read out of the compiled program (`table_reads.py` beside the pack's tool): every load from t252 is followed back to the word of `b0` and the entry it belongs to, and
an entry counts as "a number only" when nothing asks for its top bit. All 64 programs of the game that trace rays are written by hand or converted and in the pack since render-4.pack, with them
the six that do not convert at all (their data comes from their `.interface` files), so no program of the game is missing.

What to look at when rays go wrong: `LARP_PC_RENDER_LOOK=rays` with a `shot` keeps all structures of the frame, each one's life (`-past.txt`), the lists of
instances and the corners.

## Copies

`transfer.rs`: clears with the values the engine keeps for them, copies between textures, buffers and rows of texels in memory, and queries with
heaps of ours whose answers go where the engine reads them.

## Submission

`objects.rs` (what the engine takes for the console's queues, lists and fences) and `submit.rs` (what goes to the card).

The engine's lists are the order. A list of the engine's is an object of ours with a row of orders in it: run this list of ours, wait until a word is at
least so much, write a word, tell when the card is here. Our recorder's lists are filed there as they end; the waits and writes come from the
engine's own code, which calls the list's methods for them. When the engine gives a list to its queue the row is taken out at once: it uses the list
again right after the call.

The queues: one for graphics and four for computing, each a queue of the card's. `Submission::go` works the rows off: what follows one another without a
wait goes to the card in one call (110 calls a frame before, about 5 now).

* **Words.** The engine's waits compare for "at least", and its values only rise; each word is a place in the title's memory. A write behind work of ours
  becomes a signal of the queue's fence, and a wait for that word a wait for the signal, on the card. A wait for a word the processor writes
  (one a frame) holds that queue's row back until the word is there.
* **Whoever sleeps on a word has to be woken.** On the console the engine's threads watch the memory of a word; here they sleep on it (`Word::wait`, in
  place of the engine's `+0x4FB0A90`), so `Word::reached` stores and wakes. Without the call they woke by their time-out: 40 frames a second
  instead of 47. The log says how many waits ended which way; "not woken" has to stay at nought.
* **Allocators.** The engine has an object "memory for lists" for each page of its arena (216 for each kind) and nobody there checks for an empty
  pool. Two noted on one page are one too many when many threads record, so `tokens.rs` gives the older one back. Ours are only there to be asked for: the
  allocators of our lists are the recorders'.

What this brought: the frames of a still camera follow each other within 0.1 ms (2.3 to 2.8 ms before), and computing beside the graphics works
(50 frames a second at the beach against 47 without, with five recording threads instead of eight).

## Present

`present.rs` knows when a frame ends, `screen.rs` shows it. When the engine calls its queue's present, on the thread that feeds the queues, one small list
draws a triangle into the next buffer of the window: the engine's picture, its interface over it, the panels, and for a test scene a copy to read back.
Then the window's present (`screen.rs`; the window itself is `system/window.rs`). The picture's
buffers are ours, three of them. HDR is the player's setting and changes the buffers' format and the last step of the shader (`shaders/screen.hlsl`).

Frame generation moves what is in a picture; the interface does not move with the world. So with frame generation the same list draws the picture
without the interface into one texture and the interface (with the panels) into another, four pairs in turn, and the library lays the one over the
other itself, over its own pictures too (`streamline/apart.rs`). At 3840x2160 the engine draws its interface into the picture: there is none apart.
The black bars of a film scene go with the interface, with whatever is written on them: they would be drawn into the moving picture at their edges. The
recorder knows them by the scissor of the engine's last draw into its picture, which leaves them out (`film.rs`, as in Fidelity). With the setting
`no_letterbox` there are none (`engine/letterbox.rs`): that scissor is all of the picture then.

### Pictures wider than 16:9

`src/wide.rs`, `src/engine/wide.rs`. The setting `resolution` has five sizes wider than 16:9. The engine's own list of output sizes has five that are all
16:9, and it takes 2560x1440 for one that is not there: the player's size takes the place of the largest in that list, and goes into the engine's
settings like any other. The world is drawn in that size then. The interface is drawn as it is for every output but 3840x2160: into a picture of
3840x2160, laid out for 16:9. The present lays it over the middle with its shape kept: 2560 of 3440 pixels.

* The front end's own draw goes by an output of 3840x2160 whatever that is. The recorder knows it by its programs and its projection and gives it a
  viewport of that size, in which its vertices lie where they should.
* The mouse has two places: one in the picture, for the ground of the map, and one in the interface, for the menus and the map's cursor
  (`wide::areas`). If what is dragged on the map does not stay under the pointer, `LARP_WIDE_MAP=interface` has the ground in the interface as well.
  Over the interface the map's own ring stands for Windows' arrow; beside it the ring waits at its edge, and the arrow shows.
* The shape of the camera's picture follows from the output by itself, as far as Fidelity shows. It is measured once the world is drawn, and the log has
  it. Were it another for good, the engine would be given the right one in the six places VI-Ultrawide found (`LARP_WIDE_CAMERA=own`: not;
  `=ours`: from the start).
* The radar can stand at the left edge of the screen, and be larger or smaller (`hud_placement`, `hud_scale`; experimental). Then the interface is laid over
  all of the picture, and every draw into it goes to the middle but the radar's, which the recorder knows by its mask and its size.
* What the engine draws over all of the interface, a fade or a picture while it loads, covers the middle only.
* All of the interface can go by these two settings instead (`LARP_EXPERIMENTAL_VIRTUAL_HUD=1`, experimental in Fidelity too): the engine then lays it out for a
  picture of the output's shape and has everything at the screen's real edges, 5160x2160 for 3440x1440, and one so much larger for a smaller interface
  (`engine/stage.rs`). It draws it into one of that size. The two settings count from the start then, not at once.

A window of another shape than the picture (one of 16:9 on a wider screen) has black beside it; `LARP_STRETCH=1` fills the window.

Of an output of 5120 pixels across at most 4096 are drawn, also with DLAA: the engine's lamps light no more than that.

This is Fidelity's way (Darner's native output profile, DexNom's front end, 808squigg's map), with VI-Ultrawide's rule for the list and its places for
the camera.

### Panels

`src/panels/`: how the game runs, in a corner of the picture (F9: how fast, all of it, off), and the player's settings (F10). Nothing of a panel is
drawn by the card but the panel itself: a thread of ours works out what it says (`page.rs`), Windows' own drawing makes a picture of it in ordinary
memory (`paint.rs`), and the present lays that over the frame, texel for texel, from memory the card reads directly. A panel is painted anew when
something on it changes, the figures four times a second. While none is open, that is a look at one number a frame, and the thread sleeps.

With frame generation the library also makes pictures between two states of a panel, and where much of it has changed at once they are a mix of both. In
version 5 a player saw all of the figures flicker, and not how fast alone: the graph moved along with every painting. So what stands on a panel stays where
it is. In the graph a frame has a column of its own until a new one needs the place (a gap goes round, the columns stay), and no line comes and goes with
what is over in a moment. (The cause is read from the code and the player's log. Nobody has looked at it with a card that generates pictures yet.)

How large they are, in which corner the figures stand and what is behind them are options like others (the menu's page "HUD and stats"). A ground lets as much
of the game through as the player wants, and what is on it does not: a texel covers the more, the less it looks like the ground (`paint::covering`).

The keys come from the window (`panels::message`, before the input side sees them), pads are read by the thread while the menu is open, and the game
hears of neither then.

Pixels are drawn four at a time, and at a panel's edge some of the four lie outside of it. Nobody sees what comes of those, but they read too, and
memory given by its address alone has no length the card could hold them to: the first version lost the device. The shader keeps them inside.

## NVIDIA's models

The engine draws smaller than its output and has two upscalers to make its picture large: its own, and FidelityFX, which it calls through four functions.
`src/dlss` answers those four with NVIDIA's models: `game.rs` is what the engine meets, `ffx.rs` its calls, `ngx.rs` the library.

* Which upscaler, how much of the output is drawn and which model makes the picture change while the game runs. The engine asks for its sizes many times
  a frame, and all the answers have to be of the same choice: another one counts from the next time on that it makes all its pictures anew, which it is
  asked to do at the beginning of a frame. The model alone (the preset) changes with the next picture.
* The model begins anew when the engine says so, after a picture that was not made, and when a second or more went by since the last one: a menu or
  another program was between them, though the engine says nothing of it.
* Ray Reconstruction (`render/rr`) makes the picture from more than colours, depth and motion. Where something is missing for it, Super Resolution makes
  that one, so nothing else may count on which of them did.
* What it wants to know besides the surfaces is found by the engine's programs that write or read it (`render/rr/behind.rs`, by their hashes and the
  entries of their tables): how far the rays of reflections went, how wet and lacquered surfaces are finished, the water, the glass, and which instances
  the rays met. What is something else by the time the upscaler is called is copied right behind its program. The program and the call may be recorded
  by two threads, either of them first; so the card writes a number beside each copy, and the pass that reads one compares. A copy that is not there is
  left out, and the last frame's distances serve.
* What moves by itself and is seen only in a reflection has no motion on the screen. The instances of the structure that reflections are traced through
  are copied behind its build, and each finds itself in the frame before (`render/rr/objects.rs`).
* The light under skin is added to the picture by a run of draws of its own. A pass in front of them writes the picture's brightness down, and one behind them
  takes that from what it is then (`render/rr/skin.rs`): the difference is what the model wants to know. Both are in the middle of the engine's work, in the
  list of the draws.
* Sharpening (`render/sharpen.rs`, AMD's RCAS; NVIDIA Image Scaling until version 5) is off unless the player wants it. The model writes a texture of ours
  then, and the pass writes the engine's from it, in the same list.
* Frame generation hears of every picture that was made, by whichever model (`streamline::describe`): depth, motion, the camera of this frame and of the
  last, and whether it goes on from the last one. The camera is the engine's own record of its view, taken only if it is the one the upscaler was called
  with (`streamline/camera.rs`).
* The library says how many pictures the card puts between two: one for an RTX 40, up to five for an RTX 50. If the player wants the unlocker
  (`streamline/unlock.rs`), one branch that asks for the newer card is taken out of the library in memory, before it is asked for the number, after that,
  and once more when it has begun, because what holds the branch may be loaded by any of the three. If more than one are refused, one is asked for.
* With `frame_generator = xess` all of this is Intel's (`streamline/xefg.rs`), and nothing of Streamline is loaded: Intel's library makes the window's
  buffers and puts the pictures between, and its XeLL holds the updates back as Reflex does. It gets our own copies of depth and motion with the present, the
  camera, the picture without its interface and the interface alone, which it lays over its own pictures. (By itself it would move the interface along with
  everything else, which tears what is written on the screen: `LARP_XESS_INTERFACE=moved`. In HDR it does so still: the interface alone has another format
  than the window there, and without it the library takes all that lies behind a half-transparent part for interface.) XeLL wants to hear of every place on
  every frame's way, in order and once, and by the number the present has; on a card that is not Intel's it does nothing while no pictures are put between.
  If a file is missing or the card is refused, the window's buffers are the usual ones, and F10 and the log say why.

The figures (F9, all of them) say who made the last pictures and in what size they were drawn. If one of these is not there though the player wants it, the
settings (F10) say why in the option's text, and so does the log: what Windows, the driver or a file is missing (`streamline/needs.rs`). Reflex does not
need frame generation, which fewer cards have.

Where Reflex runs, they also say how long what the player does is on its way ("input delay"), and so does the log every five seconds (`streamline/delay.rs`):
from the start of the update to the card's last work on its picture, which Reflex measures. The number with "screen" is reckoned from that: with what frame
generation holds a picture back, half a refresh of a screen with 240 a second, and 4 ms for the controller's cable.

## Long frames

`render/slow.rs`. A player feels the few long frames. Whatever of ours can hold one up adds how long it did to a sum of its kind: a draw that waits for its
graphics program or for a texture, a texture that is made, memory that is mapped or comes from Windows, lists and pictures handed over, a thread that
sleeps until the card is so far. When the window shows a frame that took half as long again as they did before (and 6 ms more), the sums' growth since the
last frame is kept; with the rate, every five seconds, the log has the four longest: their number, how long they took, when they were over, and what there
was of each kind. All threads count together, so it can be more than the frame took. What is usual is the middle one of the last ninety.

If next to nothing is there, the engine itself was slow. `LARP_PC_RENDER_LOOKS=1` shows with what (`render/looks.rs`): a thread waits for the next picture,
and when that is late it looks at the stacks of all threads, every eight milliseconds until the picture is there. Each is stopped for some microseconds
then; in usual frames nobody is, but for one look every three seconds to compare with. The log has the stacks by numbers.

With the same switch the calls into the driver are timed (`slow::begins`): one that takes a millisecond or more has a line of its own, with the programs,
how long ago their state was made and how often a list had it set. (The first dispatch or draw with a program costs no more than the others, a microsecond,
measured with 300 of the game's programs that came from disk. What takes long now and then is the driver putting another version of a program in place, one it
compiled behind our back while the game ran.)

Nothing slow happens under a lock that every draw needs: textures of the engine's are made outside the book's lock and only entered under it (two threads
may make the same one at once; the first in stays), and each of the engine's shared tables has a lock of its own while it is written (`engine/tables.rs`).

## Looking at it

* Every `LARP_PC_RENDER_EVERY` frames (300) each part writes a line of counts. What was refused, and why, is in the first and the last line.
* `LARP_PC_RENDER_TIMES=1`: the card's own time for each program, target and kind of work (`clock.rs`); `=2` names more.
* `shot` also writes `<shot>-list.txt`: each draw and dispatch with its programs and what was bound, the order the lists ran in (`RAN`) and what was
  left out (`LEFT OUT`). `t2.5=` is entry 5 of the table in slot 2; `n2.5=` one a program takes by its number alone.
* `LARP_PC_RENDER_LOOK=<hash>+<hash>` with a `shot`: `<shot>-look.txt` says from where in the engine such a program was called (`called from`), and has
  the buffers it read, word by word; `<shot>-tex<n>.bin` is each
  of our textures it named, whole: `HTEX`, then width, height, depth, format, bytes of a row and rows as words, then the rows.
  Its buffers are there as they were right behind the call, in `<shot>-<program>-<entry>.buf`.
  The word `rays` among the hashes keeps all that rays can hit: each list of instances (`-top-<address>.bin`, 64 bytes an instance), every
  structure's line (`-structures.txt`), what became of each since the start (`-past.txt`), the corners of every triangle (`-corners.bin`) and
  where each structure's are (`-places.bin`).
* `LARP_D3D12_DRED=1`: when the card is lost, the host's failure line says which command of which of our lists it was at, by name (`crash.rs`:
  a marker in front of every draw, dispatch and build), and the address it could not read, if it kept one, with what lies there and what went
  lately. (Windows' system log has the driver's own record beside it, source `nvlddmkm`: the same `ESR` address in two losses is the same
  instruction.) With it the lists of instances are also gone through on the processor, slowly, and the first bad instance of each kind is
  written down. Without the switch the start after one that lost the card asks the player, in a window of Windows' (`question.rs`) before there is
  a device, whoever started the game: with a yes that start and the four after it keep the record, but for that slow look; with a no, or without an answer in 30
  seconds, none does, and nobody is asked again until the card is lost once more. A small file beside the player's settings, `card-stopped.txt`, tells one start of
  the other (with the switch set nobody is asked, and a start that ends before the game begins is not counted). The first keeps all of it. The other four keep the light form
  (`LARP_D3D12_DRED=light`): the runtime writes down our markers and nothing else, and draws in a row into the same targets share one. What the whole record costs
  depends on the card: another port of the game reports 5.7 pictures a second with the address alone on an RTX 5060, 19.6 with its light form and 20.4 without any, and
  37 ms a frame for the kinds of all commands on an RTX 2080 Ti (TaynanGT/Vice-Tay, issue 360 and pull request 274). Here nobody has measured it. And
  whoever keeps no record still reads there which pipelines were new to the card.
* The scene runner's `shot` also asks for a contact sheet (`sheet.rs`): `<shot>-targets1.bmp` and on, every texture we draw into in a tile of 320 x
  180 with its number, and `<shot>-targets.txt` with size, format, least, greatest and mean value and texels that are no numbers. The first
  tile that is wrong names the pass to look at.

* Scenes (`docs/scenes/test-spot.txt`): `camera X Y Z PITCH HEADING` takes the picture from a camera of the scene's own, so that two builds or
  this renderer and the old path can be compared texel by texel; `ready S` waits until every pipeline asked for is made. The title's idle camera is
  sent away while a scene runs, and time is not stopped while the title saves.
* **Pads, keys and mouse always reach the title, in a test too.** Whoever sits there can take over: from the first touch to ten seconds after the
  last the scene lets go of its camera, of time and of the player, and the title does not end before a minute without a touch. The log has `the
  player takes the controls` and `has left the controls`; what is measured or pictured in between is not compared.
  Ten seconds after the last touch the scene goes back to its place, its time of day and the title's camera (`scene: back to`), and goes on from there;
  a wait begins again.

## Switches

| switch | |
|---|---|
| `LARP_PC_RENDER_PACK=<file>` | the finished programs, with the list of the engine's pipelines beside them (`.pipelines`); without it `render.pack` beside the program |
| `LARP_PC_RENDER_COMPILE=<threads>` | compiles every pipeline that is not kept yet, and ends; the title does not run |
| `LARP_PC_RENDER_PREPARE=0` | the start does not look whether pipelines are missing, and compiles none before play |
| `LARP_PC_RENDER_KEEP=0` | compiled pipelines are neither kept nor used from disk |
| `LARP_PC_RENDER_PIPELINES=<n>` | so many pipeline states stay at the most, whatever memory the PC has (few of them: a test of taking away and making again) |
| `LARP_PC_RENDER_LEARN=0` | tells the driver every second that what it learnt about the programs is of no use any more, so that it compiles none again beside the game (`driver.rs`) |
| `LARP_PC_SCALE=<0.2 to 1>` | how much of the output's width and height the title draws itself under its own upscaler (`scale.rs`). Its own is two thirds: 1706x960 for 2560x1440. 1 draws every pixel, and so it is by itself in an output that is wider than 16:9 |
| `LARP_VSYNC=1` | every present waits for the screen's refresh |
| `LARP_NO_TEARING=1` | presents are left to the desktop, which shows them with the refresh |
| `LARP_STRETCH=1` | a picture of another shape than the window is stretched over it |
| `LARP_WIDE_CAMERA=own`, `=ours` | wider than 16:9: the camera's shape is never changed, or from the start |
| `LARP_WIDE_MAP=interface` | wider than 16:9: the map's ground lies in the interface, not in all of the picture |
| `LARP_EXPERIMENTAL_VIRTUAL_HUD=1` | wider than 16:9: all of the interface goes by `hud_placement` and `hud_scale`, not the radar alone |
| `LARP_PERF_OVERLAY=simple`, `=full` | the figures (F9) are there from the start |
| `LARP_ANISO=<0 to 16>`, `LARP_ANISO_ALL=1` | samples for surfaces seen at a slant (16); also for samplers that only mix two levels |
| `LARP_TEXTURE_BIAS=softer`, `=nyquist`, `=softest` | textures under DLSS are half a level, a level or all of what the engine adds softer ("How fine textures are under DLSS") |
| `LARP_SUN_TILES=0` | the two programs that sort the sun's shadow into blocks run in the pack's usual form, and one of them has its quick look ("Blocks of the sun's shadow") |
| `LARP_TEXTURE_DETAIL_FIX=0` | pixel programs that read textures for some pixels only stay the pack's ("Blocks of four") |
| `LARP_NIGHT_LIGHTS=1` | the six programs of the city's windows are Fidelity's, with crsN's rule for which rooms are lit ([FIDELITY.md](FIDELITY.md), "Night lights") |
| `LARP_STEADY_CONSTANTS=0`, `=1` | the pack's programs read constants as the pack has them, or at rows the driver cannot know with every card and not with NVIDIA's alone ("Constants at rows the driver knows") |
| `LARP_WINDOW_FENCE=0` | the draws that light the windows far away do not wait for the dispatches that pick them ("Barriers") |
| `LARP_PROBE_WORDS=0` | GI Ultra has light for 65,536 probes and no more ("More than 65,536 light probes") |
| `LARP_VIEW_LIMIT=0` | programs look for views at any number the engine gives, and with a card of AMD's for sizes by any handle ("No view behind the end of the heap") |
| `LARP_RR_HIT=off`, `LARP_RR_SPECULAR=envbrdf`, `=f0`, `LARP_RR_TOKSVIG=<0 to 1>`, `LARP_RR_RESPONSIVITY=on`, `LARP_RR_RAW_REFLECTIONS=off`, `LARP_RR_GUIDE_JITTER=off`, `=flip`, `LARP_RR_PREV_DEPTH=off`, `LARP_RR_SKIN=off` | Ray Reconstruction with one thing left out, or done another way, to see what it is for (`render/rr/mod.rs`, `Tries`) |
| `LARP_PC_RENDER_WAIT=0` | a draw whose pipeline is not made yet is left out instead of waiting up to a minute |
| `LARP_PC_RENDER_RAYS=0` | no structures for rays are built: all are empty |
| `LARP_RT_PREFER_STATIC_TRACE=0` | structures that stay as they are are built as the engine says, and not to be traced fast |
| `LARP_PC_RENDER_TIMES=1`, `=2` | the card's clock |
| `LARP_PC_RENDER_TIMES_NAMED=<n>` | how many kinds of work it names (36, and 14 kinds of draws) |
| `LARP_PC_RENDER_CACHED_CHECK=1` | looks for what the engine wrote into memory it shares with the card and never said it is done with (slow) |
| `LARP_PC_RENDER_LOOK=<hash>+<hash>+rays` | with a `shot`: what these programs were given, word by word, what they wrote, and all that rays can hit |
| `LARP_D3D12_DEBUG=1` | the debug layer of Direct3D (very slow) |
| `LARP_D3D12_DRED=1` | when the card is lost: which command of which list it was at, by name; every instance of a ray list is looked at (slow) |
| `LARP_PC_RENDER_SWAP=<folder>` | `<hash>.<stage>.dxil` in it run in the place of the pack's |
| `LARP_LEAVE_OUT=<hash>,<hash>` | no pipeline with one of these programs is made, and nothing drawn with it; the log says so once for each |
| `LARP_AMD_GLASS_PREPASS=1` | on a card of AMD's the pass before glass that can break (`cad3ecfdcdcf2a7d`) is not left out ([FIDELITY.md](FIDELITY.md)) |
| `LARP_PC_RENDER_EVERY=<frames>` | how often the counts are logged |
| `LARP_PC_RENDER_LATE_FILES=<ms>` | every texture of the files comes so much later (to find work that does not wait for one) |
| `LARP_PC_RENDER_LATE_FRAMES=<ms>` | the data of every frame is copied so much later (to find work that does not wait for it) |
| `LARP_PC_RENDER_LOOKS=1` | while a long frame goes on, the log gets the stacks of all threads ("Long frames") |
| `LARP_PC_RENDER_WATCH=<width>x<height>x<format>` | logs every call, in every frame, that writes a texture of this size and format of the card's |

## Its neighbours

| | |
|---|---|
| `system/window.rs` | the window; it hears how large the pictures are |
| `system/memory.rs`, `streamed.rs` | the game's memory; the renderer hears of memory before it goes back (`memory_goes`), and lends the engine's own allocator for the device's few structures |
| `system/files.rs`, `reads.rs` | reads into textures (`landing`, `landed`) |
| `system/ending.rs` | the end when the card is lost, with what is known of it (`crash.rs`) |
| `engine/textures.rs` | the engine's streaming of textures, which names them by handles (`handles.rs`) |
| `frames.rs` | which frame it is, how long one takes at least, what the log says about them |
| `pictures.rs` | pictures of the window for whoever asks |
| `libraries.rs` | what the game asks of the console's graphics libraries: the device, sizes of structures, the few that have a meaning here |
| `nvidia.rs`, `driver_profile.rs` | NVIDIA's profile for the program: room for all of its shaders (1 GiB, 2 on a card sold with 12 GB or more). Only an administrator may change it, so the launcher, which has the first file too, does that before the game starts; how busy the card is |
| `tdr.rs` | what Windows does when the card does not answer: the log says so at the start, and warns where the PC would freeze |
| `src/panels/` | what of ours lies over a picture |

## Not done yet

[FIDELITY.md](FIDELITY.md) has what this branch does not do, and what to look at first in the game.
