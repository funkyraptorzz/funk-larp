# How it works

What the mod does inside the game, for whoever wants to change it or check it. What it looks like from
the outside is in [weather.md](weather.md).

## Getting in

larp loads the DLL before the game starts. A thread waits for larp to map the game's image, then:

1. **Binds the game's own script commands by their IDs.** Every command handler starts with a check
   whose cold path stores the command's 64-bit ID, so reading that back maps IDs to handlers without
   any address table. This is ViceHook's method: on 1.0.2.1 it binds 6,820 of 6,829.
2. **Checks the engine sites it reads, byte for byte.** These are the weather type table, the held
   weather, the script thread table and the season table, from VIper's verified layout for 1.0.2.1.
   The globals are computed from the checked instructions themselves. Anything that doesn't match is
   left alone, and the feature that needs it switches off.
3. **Detours `PLAYER_PED_ID`.** Nearly every game script calls it every frame, so about 30 times a
   second the mod runs on a game script thread, where the script commands may be called.

Under PengVIn the mod host does most of this: it says where the game is, looks script commands up by
ID, and calls the mod every frame on the game's script thread, so there is no detour. The engine sites
are checked the same way. `src/os/` holds what differs between the two.

## Changing the weather

Weather changes go through the game's own commands, each of which takes the game's weather lock:

* A change is stepped every frame with `SET_CURR_WEATHER_STATE` (from, to, how far). That sets the
  state the game's own cycle moves, which everything the weather drives reads, and it goes before a
  hold. At the end the state is put wholly on the new weather, and that is held with
  `SET_WEATHER_TYPE(now, hold)`. Both weathers are checked against the game's type table first,
  because the game stores their indices unchecked.
* The game's timed transition (`SET_WEATHER_TYPE` with blend and seconds) isn't used any more. It lays
  the new weather over that state with a weight of its own, and many of the functions that read the
  state don't look at it: what they drive stays on the old weather and jumps when the new one is held.
  A hold over a state that is still on another weather also takes an extra step in the game (at
  `0x1D9081B`, a hard cut by the look of it), which is why stepping used to snap at the hold: it was
  held with the state still between the two.
* A mix is that state left part way: from Clouds to Overcast, 40% of the way, sent again every frame,
  a little further or back as the shares wander. (The game's cycle passes through the same states, but
  never stays in one.) The state has room for two weathers, so a change out of a mix goes by way of
  one of the two, and one into a mix by one of its two, all at an even speed. While a mix is up, the
  first of its two is held under it (`SET_WEATHER_TYPE`, hold but not now), which leaves the sky as it
  is: by that hold the mod tells whether a mission takes the weather or clears it.
* A game that doesn't keep a mix or a change where the mod puts it for ten seconds, or that breaks off
  three mixes in a row within ten seconds of their coming up (later, it is a script that sets or resets the
  weather, and a weather held by a mission or a menu doesn't count either), gets no more mixes and
  no slow fades until it is started again: the mod fades to single weathers and the log says so. The
  log also has the shares each mix went through.
* A change left alone would be finished by the game in a minute, and then the game goes its own way.
  So it waits, re-sent as it is, while the screen is dark, and is ended at once if a mission takes the
  weather or the mod is switched off.
* Holding a weather ends a timed change of something else's (a mission's script). So a change that is
  done while one runs is held only after it, or after five minutes. Nor does a change begin while one
  runs: it lies over all that the mod shows, and at its end the sky would drop to that at once. The log
  tells of each, since `GET_CURR_WEATHER_STATE` doesn't show them.
* Each fade is logged when it is done: how many of its steps the game took, what the game showed a
  quarter, half and three quarters of the way, and the largest step it showed. A real fade has nearly
  all its steps taken, about 25%, 50% and 75% (more where the sky was partway there already), and
  steps well under 1%.
* The weather is handed back with `CLEAR_WEATHER_TYPE_PERSIST`, which blends back to the natural
  cycle.

## The rain fix

`rain_fix = 1` reads the weather type table (0x38-byte records): a type names its kind at +0x30 and
its precipitation preset at +0x28, and the preset's `f32` at +0x18 is how hard it rains. (That number
isn't all: the game works the rain at the camera out anew each frame from other values, and takes the
preset's only where the weather is cut to. So it can rain under a dry preset.) Every rainy type whose
preset is dry is pointed at the preset of the base type that rains like it: rain and thunder at
rain's, heavy rain and thunderstorms at the thunderstorm's, showers at the shower's, drizzle at the
drizzle's, tropical storms at the hurricane's. Nothing changes unless those base presets are found by
name and rain. Each change is an atomic compare-and-swap, so a value the game wrote is never
overwritten, and missions that set their own weather get the game's presets back.

## The plan and the clock

The weathers are drawn ahead and kept as a plan, up to eight midnights from now. Today and tomorrow are sure:
that part only grows at its end, by a day at each midnight. A weather gives way only where it can't come any
more: one that can't come out of the sky a mission left, or fog planned for what has become midday. Then a
short one leads back to the plan. A sudden change that is planned comes as it was told.

What follows what is a matter of odds (`src/flow.rs`). After a mix, the next sky keeps one of its two weathers in 78
to 100% of the cases: each spell has its own figure, which goes with the time it began, so there is nothing to save.
Such a sky passes its weathers on, and so they would last longer than others and get more common. The odds of
each weather in each spell make up for that (`FITTED`). They come from simulating thousands of days again and again,
until each weather was as common as before, and tests hold them against the plain odds. They go with the setting
`mixes`, as do the odds of a weather to be a mix, so that the share of mixes is the one that is set. A storm
or heavy rain straight out of the sun begins as a small part of the sky and grows: its shares are picked for that.

The six days behind that are a draft. At each midnight the mod draws a number: with odds of 10% the draft is
drawn anew from its first day on (the one that is sure from then on), with 8% from the second, with 8% from the
third and so on, and with 50% it stays (`Engine::new_day`). So the plan for the day after tomorrow would come as it
is in 90% of all cases, and the ones for the days behind it in 74%, 55%, 36%, 21% and 10%. The weather that goes on
over the midnight in question stays, and so does its spell. What comes after it is drawn by the same rules as all
weather, whatever there was, so the spells are no other and no weather gets likelier or rarer. A test holds the two
against each other over 13,000 days.

Those are the usual odds. There are steady periods with far lower ones and restless periods with up to twice as high
ones (`Unrest`): the odds are times 0.05 to 1.95. Every 4 to 12 days the mod draws how steady it gets, anything from
one end to the other. From then on it goes half of the way there each day, with a little up and down, so one
period goes over into the next, and no two are alike. About a quarter of the time it is steady, and a quarter restless.
In a very steady period, the plan for the seventh day comes as it is in up to 9 of 10 cases, in a very restless one
hardly ever. A day further on is less sure than the one before it in all of them. The weather plays no part in how
steady it is, so this makes none likelier or rarer either (else storms that are told for sure would come more often
than others). The log says at each midnight how many of the midnights change something just now.

How likely rain and storms are on those days (`src/app/outlook.rs`) is counted, not guessed: a copy of the engine
goes through the midnights to come 240 times, once a tick, each time with other numbers of its own, and the mod looks
on how many of the days it rains between 6:00 and 22:00. What the engine itself will draw plays no part in that, but
the copy knows how steady the period is and how long it goes on, and draws the ones after it. So the chances hold in
steady periods and in restless ones. In 4,300 simulated days, rain or storms told with about 95% in a steady period
came in 95% of the cases, those told with 71% in a usual one in 70%, and those told with 40% in a restless one in 41%.
The log has these chances for each day.

The plan is on the mod's own clock (`src/clock.rs`), which goes with the game's: every in-game minute is
as long on it, five seconds, however long it really takes. So a weather planned for 15:00 comes at 15:00.
The game's own clock isn't that even. Timed in the game, a minute of it took 1.2 to 8 seconds: about 7 in
the evening, 2 to 3 at night, 4 to 6 in between, and the same hour half or twice as long on another day.
(The game's own figure for it, `GET_MILLISECONDS_PER_GAME_MINUTE`, is no help: it said 2.5 seconds while a
minute took 4 to 6.)

Weathers and changes should last minutes of play, though. So the mod times the game's clock by the hour of
day (`src/phone.rs`), starting from what was timed in the game. When a weather is drawn, its minutes of play
become hours of the game's by those figures: it gets more of them at night. From then on its hours stay, and
new figures count only for what is drawn later. A change is timed as it goes: it is given so many
seconds that it is done when the plan has it done, at the speed the clock has just now. But it takes no
less than the shortest change there is (two and a half minutes, as far as the weather lasts long enough), and
then it is a few in-game minutes late.

When the game's clock jumps and it wasn't sleep ([Sleep](#sleep)), the mod waits until that clock has stood
by it for two seconds and the screen is light. (After a load it doesn't wait: the weather is there in the first tick in which
the screen is light, before the old sky is seen. If it is over a second late all the same, it fades in.) Then the plan
stays at its hours:

* At every in-game hour, and before every jump, the mod keeps what the plan was (the last 72 of these, until
  the game is closed). After a jump back, or on by over two days, it goes back to the one nearest to that
  time, if there is one within three hours and nearer than where it was: a save loaded, or a mission tried
  again, has the weathers it had. If a further day has become sure since, that day stays.
* If a jump back of over three hours goes to hours that an earlier jump on had gone over, the plan from before that
  one has them, up to two days on. It joins the plan there is now, so the season stays on the game's date and no sure
  weather moves. (Where the two don't join, the last rule holds.)
* Else, up to two days on, the mod's clock goes along. Up to three hours back it goes back too, and the
  weather there is lasts so much longer.
* After any other jump the plan goes on at the next such time of day, whatever the date.

Missions also stop that clock, slow it down or run it fast. None of that moves a planned weather, and it isn't
timed while one runs. While the clock stands still, so does the plan. After 15 minutes of play the weather
goes on by itself (somebody holds the clock for good), and when the clock runs again, the plan is back at its
hours. Another mod's clock, in real time say, has the weathers planned at the hours they had, for as long as
those last there. What is drawn later goes by the speed it has been timed at.

The plan, the mod's clock, the game's at that moment and the figures timed are saved to `WeatherEvolved.state`, which
every later version has to read. (Up to 1.0.0 the plan was in minutes of play, by the figures timed until then. Such a
file has no `time`, and its plan is taken over at the hours it had. Two builds in between could time a mission's clock
as the game's own: their files have no `timed`, and where that shows, their figures are left out. If it was over four
times as slow or fast, the plan is drawn anew after the weather there is.) `season` is where the seasons are ([The
mod's own seasons](#the-mods-own-seasons)). `sure` is up to when the plan is sure; another version may have had more
or less of it, and all that was sure stays so. `unrest` is how steady the forecast is, from 0 to 1,000, where that is
going and for how many more days. Without it (up to 1.1.0) one is drawn, and the plan stays. It also has the settings
last played with: with others, the draft is drawn anew. `speed` is how fast the mod's clock ran, for `dev = 1` has it run
twice as fast: at another speed all times are taken over at their hours, and the season at its day (`State::at_speed`).

Long spells are the exception: they are drawn in in-game days, by the length of a day as the mod has
timed it (taken as 4 hours of play at most, so a clock slowed down to real time doesn't make it rain
for two days of play). The odds that the next spell is a long one follow from that length too, so that
they come as far apart with any spell lengths and at any speed of the clock.

## The mod's own seasons

`src/season.rs` has them. All that is kept of the year is one line in the state file: the number of a season, counted on
through the years, the midnight it began at on the mod's clock, how many days each lasts, and the `first_season` it was
begun with. Which season there is at any minute follows from that, and so do the borders and the moods: they are
random numbers that go with the season's number (and so are its heat waves), so a restart changes none of them and
nothing else has to be saved. The number begins in a random year. An older version of the mod leaves the line out, and
the next one that knows seasons begins a year.

What a season does is a list of odds (`Climate`): so much more or less for bright spells against unsettled ones, for
fair against light ones, for storm systems, for each kind of long spell, for a storm straight out of the sun, for
clear days behind a storm system, for how restless the forecast gets, for cooler air, and for each of the 24
weathers. Each number is a logarithm that is added to that of the odds the settings give. So a season, its mood and
its neighbour around a border add up, nothing gets impossible, and a season that has no say leaves the odds as they
are. The numbers come from simulation (`examples/seasons.rs`), which gives the figures in
[weather.md](weather.md#the-seasons), and tests hold the main ones.

* **When it counts:** for what is drawn, by the time it is drawn for. The first season begins on the day there is when
  the mod first runs with them (or gets another `first_season`). What is sure by then stays as it is, whatever
  season its hours are in by the new settings, so the odds show from the draft on. As a save comes in, the game may
  not know its chapter yet. So the mod asks for it until the game has been in sight for a minute, and if the
  seasons have just begun with another one, they begin anew with the right one. Later chapters change nothing. What is
  sure by then stays here too: on a first start with a chapter told late, today and tomorrow can still hold weathers
  of the season first taken.
* **Moods** (`Cycle::mood`): eleven traits (`Traits`), each drawn by the season's number from -1 to 1, mostly near 0.
  None knows of the others, so they add up as they come. Some go with a season more than with another (`Trait`): fog
  goes with autumn and winter, showers with spring. The hurricanes' one is that of the whole year, so that a summer and
  the autumn behind it agree. A trait that makes a weather likelier by a logarithm would make it more common over the
  years, so the logarithm of the mean is taken off again (`evened`). From 0.5 on a trait is told: `Cycle::known_for`
  has the two strongest, but for a second one that sounds like the opposite of the first (calm and electric).
* **Early and late** (`Traits::late`): one of the traits moves the border itself by up to three tenths of a season, 9 days
  at the most. Only the odds and the versions go by it (`Cycle::beside`). What day of the season it is, the recap, the
  alerts and the sun go by the calendar.
* **Borders:** each has a width of its own, from a tenth to a quarter of a season to either side. Within it the odds go
  from one season's to the other's, half and half at the border itself. Which season's versions a spell has is drawn
  for the whole of it by the same share, so they don't take turns with every cloud.
* **Cooler air** is drawn for a whole spell too: the cool versions come together.
* **How well the days can be told:** a season moves the middle that the periods go to (`Unrest`), not each of them.
* **Hurricanes and tropical storms** have a time of their own, around the end of summer, on top of the seasons
  (`tropics`). How many there are over a year hardly goes by the settings: where these bring fewer or shorter storm
  systems, both are likelier in them (`Climate::with_tropics`).
* **Days unlike the rest** (`Stretch`): a heat wave in some summers, late summer days in some autumns. When they are, how
  long and how strong goes with the season's number, too. They add to the odds like the rest, over a day at either
  side: much more sun, no cooler air, few storms. Behind a heat wave storms are likelier for a day. So the weather
  there is keeps its time when they begin, and a wave can be broken early or bring no great heat. The log names them, and what the season is known for.
* **What follows what**, the lengths, the mixes and the fades don't know the seasons. The `FITTED` odds were
  worked out without them, and the season's own come on top.

The game's date is at another time of the year, and loads and missions move it. So the app leaves it out.

**How the last season was** (`src/app/recap.rs`). Every ten seconds, with the look for the alerts and also without them,
the mod adds the weather there has been to a diary of this season and the one before it (`Diary`): the kind, if it
rained or stormed, and the least and the most degrees, by the minutes of the season instead of the game's date. An
older save takes back what comes after it, a mission's weather and time are left out, and a night slept through counts
with the weather that was planned for it. After a load the game's clock is the save's at once and the plan follows some
seconds later, so there is no look in between (`Report::astray`): the season would seem to be on another day, or over.
It is in `WeatherEvolved.days`, beside the state file, written once a minute if there is anything new, and when the
game closes. Without the file, or without a state file, it starts afresh. Nothing in the plan goes by it.
The page (`Recap`) is worked out from it each time. A heat wave is told as the player saw it: three sunny days in a row
in summer or more, each with 32 °C (90 °F), whether or not the season was to have one (`Stretch`). Where it was, two are
enough. A late warm spell is told if the autumn was to have them and at least two in a row came out sunny. The line at
the top tells of a mood if the season was known for it, the days that there were more of than usual don't say something
else, and its weathers were more common than usual (`usual_share`). For a crisp or a mild winter the diary keeps when
the skies cleared behind each cold front, and there have to be more or fewer than usual (`FRONTS`). An early or a late
season is taken as it was. What is usual (`USUAL` and `usual_share`) are the figures of `examples/seasons.rs`.

**Sunrise and sunset** (`src/sun.rs`). The game works its sun out anew in each frame from two things: the day of the year,
which says how high the sun goes and how long it is up, and when it is noon, which it has in a list by that day.
From the two it finds sunrise and sunset by the quarter of an hour, and the light, the shadows and what counts as night
go by those. What comes out can't be changed for longer than a frame, so the mod changes what goes in. The day of the
year belongs to the part of the story's season that the game is in, so the mod writes its own into all of them and into
the sky's own number. Noon it writes into the list, for that one day. All of it is only in the game's memory, and what
was there is kept and given back.

`Day` works the same sun out as the game does, also that it is slower near sunrise and sunset. So the mod can look for the
day and the noon with which the sun is seen to rise and set at the times of the season, to two or three minutes
(`Day::of`). It takes one whose quarters of an hour are the same all over the map, for the game goes by how far north the
player is. Before anything is written, the game's own sun has to stand where it is worked out (5° off at most), with
sunrise, noon and sunset as worked out too. If it never does, all of it is left alone. Behind a loading screen the game's sky
may not go with the clock yet. In 1.0.2.1, which all this was read in, the day is written there without that look, and the
looks that follow in sight still give the game its own back if its sun doesn't go by the mod's day.

A new day comes once each in-game day, in the night: when the sun is more than 23° under the ground by the old day and
by the new one, and the sky's clock (0 at midnight, a half at noon) hardly moves. Or it comes at once on a dark screen.
With the mod off or with `sun_times = 0`, the game's own day goes back in the same way.

A mission can put the game on another part of its season, which has another day, and the game goes by that day as soon as
no weather is held: the sun would jump. So in a mission all parts have the day that is seen. The game's own day for the
part it is on comes when nobody sees it, and only while no weather is held. After the mission the mod's day comes the same way. For
three seconds after a jump of the game's clock the mod doesn't check the sun, since the sky follows a little later.

If the game has put
its own there again, as while a save loads, the mod puts its back at once. If that happens in sight six times in a minute
or twelve in half an hour, or if the sun turns out not to go by the mod's day, the game keeps its own until the next
start.

The log tells each step, in lines that begin with "the sun:": the game's own day at the start and each change. A
second, a minute and then each in-game hour later (after two days or so once a day, at 15:00) it has how high the sun
stands in the game's sky and how high it is worked out, and how far it went at most from one tick to the next. All is well
if the two agree, and if the furthest it went is well under a degree but for the nights with a new day.
What the app and the alerts tell of sunrise and sunset is what the sky has, and for the days to come what the seasons
have, as long as the mod's days hold.

## The game's seasons, versions and names

The season of the game still counts wherever the mod has let go of the weather, so with `SET_SEASON_AND_CYCLE`
(the command the game's own season script uses) the mod puts the game on the season of the chapter the
save has reached (from the game's story flags, read with the read-only `IS_STORY_FLAG_SET`), as that
script would. It does so only while nothing holds the weather: when the game starts, and in the
moments after a mission that had it.

The game's type table holds every season's types at once (`am_rain_su`, `am_fog_au`, `am_clear_w`...), so the mod can
hold any of them in any chapter. Beside the seasons there are cool, thin and thick types (`am_clear_cool`,
`am_shower_thin_su`) and some with a name of their own (`am_veryfoggy`, `am_convection_su`), and the mod names a version
by all of that: "Shower (thin, summer)", "Scattered clouds (building, summer)". The spells are drawn in
kinds of weather, and the version is drawn when a weather is planned, so the plan, the phone, the schedule and the
state file all know it: by the season and the air of its spell (`Air`; with `seasons = 0` each is as likely), by how
rare it is and the hour (`Sort`), and by the season's mood (`Traits::of_sort`). One that is out of its hours, such as
building clouds at night, doesn't stay on in the next sky either. A shower has fourteen versions, dark overcast one,
and most kinds lack a season or two. The showers under an open sky exist only
as seasonal types, so spring's stand in for a general one, and for winter's, which the game doesn't have.

What the phone shows for a weather (its icon by day and by night, the picture behind the Weather app,
the words and the temperature) is in a record of the weather's own, and a few types have none: in
`am_overcast_light` the phone's home screen and Weather app would show 0 degrees and no icon. So another version of
the same kind stands in there (`src/stand_in.rs`): one of the same season that has what is missing, else the
general one, else any. When the game's data is loaded, the mod looks up all five for every version it could
bring, and the log says what is missing. From then on it watches the scripts' calls of these five look-ups
(PengVIn's native watch), and for a weather without a value it asks the game for the other one's. It does the
same for the game's own answer about the weather there is now, by which the characters are cold or hot. Where the
calls can't be watched, the mod leaves out the versions without an icon. If most seem to have none, it isn't
the weathers that are wrong, and nothing is left out.

Most weathers have two names. "drizzle" is another name for the game's type `am_drizzle`: the game
takes both, and reports `am_drizzle` back. The mod asks for the plain names, so it puts what the game
reports back into those before it compares (`src/names.rs`). The log lists the pairs.

The game's `weather.xml` has 168 types. The mod brings 140 of them, in all their kinds and versions. The rest are 13
for certain missions (`AM_MISSION_...`), one to measure colours by, and 14 from an older game under the plain names,
among them `HAIL`. The sandstorm (`SandStorm`) is from there, too: it is the only one of those that the mod brings. The
plan has it as a version of heat haze, and `Engine::draw_on` makes one of a haze now and then. "hail" is another name too, for a type `AM_Hail` that the game hasn't got.

## Missions

Missions are recognised by the game's mission flag (`GET_MISSION_FLAG`, what `SET_MISSION_FLAG` sets),
once it has been seen off in the session and for no more than an hour on end, since only scripts clear
it. The mod steps aside only once the mission sets its own weather (or clears the mod's), until the
mission ends. The mission controller module being loaded (one of the modules a script thread links,
found as VIper finds it) only says that there may be one: the game has it loaded in free roam too.
Then the mod steps aside for a weather that something else holds, or for its own being cleared while the
game's clock stands still. The flag can go off before a mission is over, and the last part mostly has the
clock stopped or slowed down. So the mod takes the weather again only once nothing has held one for a minute
in which that clock went on by itself for five in-game minutes, or after 20 minutes. (A weather still held
counts too, once the flag has told a mission in this session.) After 20 more seconds it begins a change from
the sky there is to what the plan has by the end of it, as long as any other. If that weather can't come out
of that sky, a calmer one comes first. A loaded save clears the mod's hold. That is no mission's doing:
the mod's weather is there again as the screen clears. Where the flag can't be read, the module counts
as a mission.

As a mission ends, the game can drop its sky from one frame to the next: a type laid over the state, or a held
one that scripts reset. What comes then is the game's own schedule. So the mod watches the sky in a mission
(`src/left_sky.rs`). If a quarter of it or more is another weather from one look to the next, and nothing holds,
lays over, steps or sets a weather, it gives the game the state of the look before, and again every tick until
its own change begins. It does so only in plain sight, with the mission flag off, after a weather of the
mission's own and within a quarter of a second. It lets go as soon as something else has the weather, or when
something has taken that sky off five times. A script that sets a weather without holding it is told by the
schedule, which the game moves to that weather (0xAB46140) a frame before the sky can show it: so where the
schedule has just moved, the mod waits for the next look.

A script can also let go of its weather slowly (command `0xB271E5BC174BBA1F`: a weather, the seconds to it, and the
seconds from it back to the schedule). The game then sets a mark (0xAB461C6) and those seconds (0xAB461C0). Once the
weather is there, its update (0x2371B40) picks what its schedule has by then, begins a timed change to it that isn't
held, and takes the mark off again. In 1.0.2.1 only one place sets the mark (0x2372260), and whatever sets, holds or
clears a weather puts both back to 0. So the mod knows the game's own way back from a script's change: no mark, the
seconds still there, a change that isn't held and takes just as long. It clears that change as it begins (the game's
`CLEAR_WEATHER_TYPE_PERSIST`), under the same conditions as above, and keeps the sky there is by then in the same way.
While the mission flag is on or the screen is dark it lets it run, and stops it where it is after that. The first
fade out of the mission's sky is then one like any other.

If the mission isn't over after all, its next scene has
the sky of the last one until it sets another. Where the mission's sky is gone all the same (it went behind a
dark screen, say), the change to the plan takes 6 to 8 minutes of play, with `fades = even` 90 seconds.

## The phone

The phone's Weather app shows the weather the game runs as the weather now, so that part follows the
mod by itself. Its next hours and tomorrow come from `GET_WEATHER_FORECAST`, which reads the game's
own calendar. Under PengVIn the mod watches the scripts' calls of that command (the host's native
watch) and, once the game has answered, writes its own coming weather and that weather's temperature
over the answer. The coming weather is read off the plan, each weather from halfway through the fade
to it, and of a mix the one that has the larger share at that minute. If the command can't be watched,
the log says so and the app keeps the game's forecast.

How warm a weather is depends on the hour, but the game has a command only for the temperature now. In
its files (`common.rpf`) each weather type names one of eight curves over the day, from cool to very hot. The
mod has a copy of them (`src/heat.rs`). They run by a clock of the season's own, 88 minutes behind the
player's in one summer morning's log. No command gives it, so the mod finds it: it asks how warm five
weathers are now, and looks for the minute at which their curves have those temperatures. A mix is between
its two by their shares. If no minute fits, later hours are as warm as now, and the log says so.

**Weather+** is the mod's own app (`src/app/`), added with PengVIn's `phone` table while the mod loads. While
it is open, a tick each second gathers what it tells: the plan, by the hour as far as it is sure and as a whole for
the days behind that, the settings for the language, the clock and the temperature, sunrise, sunset and wind from
script commands, and the county. The county is the nearest of the scripts' areas of that kind; no command gives the words of
its name, so the game's own text lookup is called for them, under its lock and after a check of its
bytes. If anything of that fails, the app does without it: a command that faults isn't asked again, and
without the county the app shows its own name. All else it writes is the mod's own, in English and
Italian (`src/app/words.rs`). It is added as "Weather+" before the game's language can be asked, and
becomes "Meteo+" once that is Italian: added again under the same key, an app keeps its place.

It asks to be there instead of the game's Weather app (`replaces` of PengVIn's `phone` table). PengVIn lays
out the home, so the game and its saves know nothing of it, and the game's app is there again once ours is
gone: without the mod, or after a panic in the app. If the mod itself has stopped, ours steps aside. Only
this fork's PengVIn can do that. Another refuses an app that asks for it, and then ours is added beside
the game's; the log says which it is.

The phone gives a mod's app no sounds, so the mod plays the game's (`src/app/sound.rs`). The game's data
(`data.rpf`) lists what each part of the phone plays: the home screen `NAV_UP`, `NAV_DOWN` and `ACCEPT` of
the set `PHONE_APP_SOUNDSET`, and every app `BACK` of its own set, for the Weather app
`PHONE_APP_WEATHER_SOUNDSET`. The log has a line on which of them were there.

**The moon** (`src/moon.rs`). No script command tells its phase, and the game doesn't take it from the calendar.
Its sky code counts the days since 1970 on the game's date, sends the moon round by them on a path that its
settings files give, and lights it from where the sun is. The mod reads those settings where the game keeps
them, after a check of the code's bytes, and works out the same for any night. In 1.0.2.1 the moon goes round once in
exactly a day, and its path never goes under the ground. So it doesn't go by the date: how it is lit changes by the hour
and, with the sun, by the season. The app shows it through the night, and a full moon is one that gets to 97% in clear
hours of the night (`Moon::full_between`), which happens around the middle of winter. The game also keeps how
much of the moon is lit now. The mod compares its own result with that once an in-game hour, from five seconds after the
game came in sight (while a save loads there is nothing yet), and ten in-game minutes after one that was wrong. The app
has a moon while more than two thirds of the last five were right. The log has a line for each comparison
("the moon: …"). Nothing is written.
The same path gives where the moon is in the sky at any minute, and from which side it is lit, which is how the app's
graph has it. The sun's way there is half a circle from sunrise to sunset, which at Leonida's latitude is close to
what the sky has.

**The best moments** (`src/app/moments.rs`) are the longest stretches of the plan with weather that suits
them, at the hours that suit them, if they are long enough: two hours for the beach or the stars, four for a
drive. Some go by what was before: the sky after a storm, or the evening of a hot day. The plan has only what
is to come, so the mod remembers the weather of the last day while the game runs. After a start there is none of
it, and such a moment may be missing until the next one.

**The settings** that the app changes are in `src/settings.rs`: their keys, the values to choose from, and the
writing. Changes count 0.4 seconds after the last press, or when the app closes, on a tick: the engine goes on
with them as after a restart (all that is sure stays, and the draft goes), and the alerts look at the new
switches. After a new forecast they also forget what they have told, as that weather doesn't come any more.
Then the file is read again and written with only those values replaced, through a second file that takes its
place, so there is never half of one. The log has a line for each change.

**LB and RB** aren't among the presses the phone gives an app, and left and right are for what is on a page. So
the mod asks PengVIn for the keys and a pad's buttons as well (`set_pad_keys`, `on_key`), which come before the
phone and the game get them. While the app is open it takes those two, and Q and E. What the two do it tells
PengVIn as well (`tab_before`, `tab_after`), which puts them in the game's help of buttons if it knows these two.
With any other the help leaves them out. PengVIn keeps a press that a
mod has taken from the game until the button is up again. Whether the app is open it asks the phone, for each
press: a menu that comes up closes the app there at once, while the app is only told on the script's next tick,
and there is none in a pause. All others, and these while the app is closed, go on to the game as ever.

The pages are drawn on a thread of the mod's own, only when something on them changes, which takes about
10 ms, and handed to PengVIn as a picture. A panic in the app takes it off the phone and leaves the
weather running.

## The alerts

Every ten seconds the mod looks at the plan as Weather+ has it, and works out if something in it is to be
told (`src/app/alerts.rs`). It keeps from when to when it has told of weather that is at least so rough, so
that a weather moved by a few minutes, or one that goes on from another, isn't told again. The best moments
and their words are the page's own (`src/app/moments.rs`), so both say the same. In a mission, by
the game's flag for it, while the phone is out, and while the game is paused, it only takes note of what the weather is.

In a pause the mod still ticks, but the phone's script stands still and shows nothing. The mod tells a pause by the
game's timer (`GET_GAME_TIMER`): the game's code (0x22264D0 in 1.0.2.1) moves it in every frame but in a pause. An alert
comes once the timer has run for two seconds again, and the phone's 15 seconds (below) go by the time the game goes on.

Of the days ahead it keeps what each was like when the player last knew of it: fine (sunny or cloudy) or bad
(rain or worse). Overcast and misty days are neither, and no change. After a midnight, once the chances are worked
out again, it looks for a storm that has become likely, and then for a day that went from one to the other. The
days that the player's own settings have changed are taken in without a word.

What it has told of whole days (the morning, the evening, the heat, storms ahead, and what the days ahead were
like) is in `WeatherEvolved.alerts`, beside the state file, so that a restart doesn't tell it again. A save from less than a
day before, as with a mission tried again, keeps it too. With one from longer ago, or from over two days later,
whose days have other weathers, all of it is forgotten, except what goes by the season: that it began, how the last one
was, and a winter's first cold front. The season goes on over any save, so each of these is told once in it.

How one is shown is in `src/app/notice.rs`. There are three ways, each where the one before can't be had:

1. **A notification of the phone.** A PengVIn that can do it has the phone's own script show one, as it does for
   a call of an unknown number, and puts the title, the words and the picture in. It is asked for with a flag on
   `start` of PengVIn's `calls` table, which any other PengVIn refuses. If the phone hasn't shown one after 15
   seconds of play it is taken back, and after two of those the mod doesn't ask again. Nothing of it is in the save.
2. **A card of the game's**, as it has for its tips, made with the game's own functions as VISE does it.
   Their first bytes are checked before, so with another version of the game there is none.
3. **A line of PengVIn's** at the top.

The sound is the phone's own for a notification (`notification` of `phone_soundset_default`), and the red dot
is the mark that PengVIn has for a tile on the phone's home. The log has a line for each alert, and says
which way it was shown.

## Sleep

Sleeping makes the game's clock jump, and so do loaded saves and missions. They are told apart by who
moves the clock: scripts do it with a few commands (`SET_CLOCK_TIME`, `ADD_TO_CLOCK_TIME` and others),
and a load, as far as is known, without them. The mod watches those calls too and
adds up how far each one moved the clock. Once it has rested for half a second and the screen is light
again (or for three seconds in plain sight), and no mission flag and no loading screen, that time was
skipped: the mod's clock goes on by as much at once, and the weather is the one the plan has there. On a dark
screen that weather is there at once, else it fades in over 15 seconds. A move back, or of less than
five minutes or more than two days, isn't sleep ([The plan and the clock](#the-plan-and-the-clock)). The log has a line for each of five minutes or
more.

## Safety

Every call into the game is wrapped in structured exception handling (`src/guard.c`), or under PengVIn
made through its guarded calls. A command that faults is logged instead of crashing the game, and
after 20 faults the mod stops itself.
