# The mod in short

How Weather Evolved works, what its weather is like, and what to keep in mind when changing it. Start here. The details
are in [weather.md](weather.md) (how it plays), [how-it-works.md](how-it-works.md) (what it does inside the game) and
[development.md](development.md) (building, tests, tools).

State: 1.2.0 (29 December 2026).

1. [What it does](#what-it-does)
2. [How a weather is drawn](#how-a-weather-is-drawn)
3. [Seasons](#seasons)
4. [The plan and the clock](#the-plan-and-the-clock)
5. [What the weather is like: a simulation](#what-the-weather-is-like-a-simulation)
6. [Examples](#examples)
7. [Rules that must hold](#rules-that-must-hold)
8. [Where to change what](#where-to-change-what)

## What it does

The mod makes all the weather in free roam. It draws it days ahead, writes that down as a plan, and moves the game's
sky along the plan. The phone, the alerts, the schedule file and a night's sleep all read the same plan, so what they
tell is what comes. Missions keep their own weather.

```
settings ───────► engine ─────► plan ──┬─► the sky              runtime.rs, fade.rs
(config.rs,       (brain.rs,           ├─► Weather+, alerts     app/
 settings.rs)      flow.rs)            ├─► the game's own app   phone.rs
                    ▲     ▲            ├─► the schedule file    schedule.rs
game's clock ───────┘     │            └─► kept over restarts   state.rs
(clock.rs, skip.rs)       │
                       seasons ──────► sunrise and sunset       sun.rs
                       (season.rs)
```

`Runtime::frame` in `src/runtime.rs` runs every frame on the game's script thread: it looks at the game (mission,
clock, sky), lets the engine decide (`Engine::tick` gives an `Act`), and does that.

| Time | |
|---|---|
| In-game day | About 2 hours of play, uneven from hour to hour |
| In-game hour | About 5 minutes of play |
| Weather minute | What the engine counts in: 30 to a minute of play, 2.5 to an in-game minute, 3,600 to an in-game day |

## How a weather is drawn

Weather comes in **spells**. A spell sets which weathers are likely, not which ones come.

| Spell | Share of a year | Lasts | Weather in it |
|---|---|---|---|
| Fair | 23% | 20 min to 3 h of play | Long sunny or clear stretches, a few clouds or haze |
| Light | 18% | the same | Sun and clouds by turns |
| Changeable | 34% | the same | Anything from sun to thunderstorms |
| Storm system | 17% | the same | Overcast, rain, thunder, storms, now and then a hurricane |
| Long: rainy, grey or sunny | 8% | half an in-game day to two | A few weathers of one sort, by turns |

After a fair or light spell comes a changeable one or a storm system. A long spell comes about once in 10 days.

When a weather is over, the next one is drawn in this order:

1. **Spell.** If it is over too, a new one is drawn.
2. **Storm out of the sun.** Now and then a sunny sky goes straight into a storm or heavy rain.
3. **Alone or mixed.** About one weather in three is a mix of two (`mixes`).
4. **Out of the sky before.** After a mix, the next sky keeps one of its two weathers in 78 to 100% of the cases.
5. **Which weather.** There are 24 kinds. The odds are the spell's table × the season × the hour of the day × how close
   it is to the weather before. Clouds mostly come before rain, and rain eases off before the sun is back.
6. **Version.** The game has most kinds in several versions: general, seasonal, and of a sort (`Sort` in
   `src/brain.rs`): cool, thin or thick clouds, patchy mist, dense or sea fog, heavy showers and so on. One is drawn that
   goes with the season, the air of the spell and the hour. The rare sorts are rare (`Sort::percent`), and a season's
   mood brings more of those that suit it (`Traits::of_sort`). A haze by day is now and then a sandstorm, if no rain is
   next to it.
7. **Length, shares and fade.** Usually 8 to 24 minutes of play. The shares of a mix wander while it lasts. A typical
   fade takes about 6 minutes, a quick one 2.5, one in nine 10 to 24, and a longer way takes longer.

The hour counts: mist towards dawn, fog overnight, haze at midday, thunderstorms in the afternoon. The
[season](#seasons) moves the odds in steps 1, 2, 5 and 6. The rest is the same all year.

## Seasons

Winter, spring, summer and autumn follow each other, 14 in-game days each, a day being about two hours of play. The
first is that of the story's chapter. From there they go on by themselves (`src/season.rs`).

| Season | What it is like |
|---|---|
| Winter | Mostly fair and easy to foretell. Rain comes in bands, often with clear cool days behind it. Mist and fog |
| Spring | Mild and changeable: showers, and sun in between |
| Summer | Hot and sunny, with a storm every couple of days, many of them straight out of the sun |
| Autumn | The wettest and the hardest to foretell, often grey, with some sun in between |

* **Odds, not rules.** A season adds to the odds or takes from them (`Climate`): sun, storm systems, long spells, storms
  out of the sun, restless forecasts, cooler air, and each of the 24 kinds. Rain, storms and sun can come at any
  time. Only the versions that the game made for one season keep to it. For the winter it made no showers out of a clear
  or a mixed sky, so spring's come then, as a rare thing.
* **Soft borders.** Around each change, for a tenth to a quarter of a season to either side, both seasons count.
* **No two years are alike.** Each season has a mood of eleven traits (`Traits`, `Cycle::mood`): how stormy, sunny, foggy,
  showery, hazy, tropical, electric, crisp, dramatic and drizzly it is, and how early or late. The season's number draws
  each of them, mostly mild, now and then strong. None goes by another, and they add up. Weather+ tells the strongest, two
  at most (`Cycle::known_for`): "High cloud cover", "Frequent fog". Over the years they even out (`evened`), so no
  weather gets more common by them. An early season moves only the odds and the versions (`Cycle::beside`), not the
  calendar or the sun. [What each one changes](#what-the-weather-is-like-a-simulation).
* **Cold fronts.** In winter about every other band of rain or thunder ends in a settled sunny spell with cooler air. An
  alert tells of the first one.
* **Heat waves** in some summers, **late summer days** in the middle of some autumns (`Stretch`): about three days in a
  row on which sun and heat are much likelier, and storms less. Behind a heat wave a storm is likelier. These are odds,
  too: a storm can break them early.
* **Hurricanes** and tropical storms are likeliest from late summer to the middle of autumn (`tropics`), and rare but
  possible in the rest of the year. Over a year there is a hurricane about every 85 hours of play and a tropical storm
  about every 45, with other settings for the spells as well (`Climate::with_tropics`).
* **Sunrise and sunset** move by some minutes a day, from 7:10 and 17:45 in the middle of winter to 6:40 and 20:10 in the
  middle of summer, the longest day that the game's sky can have. The game works its sun out in each frame, from the day
  of the year and from when it is noon on it. So the mod writes those two (`Day::of` in `src/sun.rs`), once a night with
  the sun deep under the ground, or on a dark screen. (Times written straight into the sky were gone within a tenth of a
  second.) In a mission the day stays the one that is seen, and another comes only unseen. The log tells how it goes, in lines that begin with "the
  sun:".
* **The moon** is the game's own (`src/moon.rs`), and the mod leaves it as it is. It never sets and doesn't go by the
  date, but it grows through the night and with the seasons: 42% lit at midnight and 88% before sunrise in the middle of
  summer, 77% and 97% in the middle of winter. For Weather+ a clear night in which it gets to 97% is a full moon night,
  about six in a winter.
* **In Weather+:** a page for the season there is, and "Summer summary" for the one that is over, with a short alert. The
  days for that are kept in a file of their own, `WeatherEvolved.days` (`src/app/recap.rs`). Nothing in the plan goes
  by it.
* **What stays the same all year:** how the spells work, how long everything lasts, the mixes and the fades.
* **Settings:** `seasons`, `season_days`, `first_season`, `sun_times`, `alert_season`.

## The plan and the clock

* **Today and tomorrow are sure.** Behind them are six days of draft. At each midnight one more day becomes sure, and
  some of the draft may be drawn anew, the last days most often. There are steady and restless periods for that,
  more steady ones in winter and more restless ones in autumn.
* **The chances** for the draft days are counted: a copy of the engine plays them 240 times.
* **The plan goes by the game's clock.** A weather planned for 15:00 comes at 15:00, however fast that clock runs.
* **Sleep** moves the weather on. **A loaded save** or a mission that sets the clock leaves the plan at its hours.
* **Missions.** The mod steps aside once a mission sets its own weather. Afterwards it keeps the mission's sky for a
  moment, and then fades to what the plan has.
* **Restarts, updates, new settings.** `WeatherEvolved.state` keeps the plan. New settings count from the draft on.

## What the weather is like: a simulation

4,000 years, which are 224,000 in-game days, with the default settings, played by the mod's own engine without the game.
A mix counts for both of its weathers, by their shares.

| Share of the time | Winter | Spring | Summer | Autumn | Year |
|---|---|---|---|---|---|
| Sunny, clear, high pressure | 43% | 34% | 36% | 26% | 35% |
| Clouds and haze | 21% | 24% | 21% | 17% | 21% |
| Overcast | 17% | 16% | 13% | 20% | 17% |
| Mist and fog | 5% | 3.5% | 1.5% | 4.5% | 3.5% |
| Drizzle and showers | 6% | 11% | 10% | 13% | 10% |
| Rain and heavy rain | 5% | 6% | 8% | 11% | 7.5% |
| Thunder and storms | 2.5% | 5% | 10.5% | 8.5% | 6.5% |

| Of a season's 14 days | Winter | Spring | Summer | Autumn | Year |
|---|---|---|---|---|---|
| With a storm or heavy rain at some time | 2 (0 to 5) | 4 (2 to 8) | 7 (4 to 11) | 6 (3 to 10) | 5 (2 to 9) |
| Without any rain | 7 (4 to 10) | 4 (1 to 7) | 3 (1 to 6) | 3 (1 to 5) | 4 (1 to 8) |
| Sunny for half of the daytime or more | 6 (4 to 9) | 4 (2 to 7) | 5 (2 to 7) | 3 (1 to 6) | 5 (2 to 7) |
| Without sun in the daytime | 3 (1 to 5) | 3 (1 to 6) | 4 (2 to 6) | 6 (4 to 9) | 4 (1 to 7) |

| | Winter | Spring | Summer | Autumn | Year |
|---|---|---|---|---|---|
| Hours of rain a day | 3½ | 5½ | 7½ | 8½ | 6 |
| Storms and heavy rain straight out of the sun, in a season | 1.2 | 2 | 3.4 | 1.8 | 2 |
| Days with fog | 6% | 5% | 2% | 9% | 5% |
| Days of 32 °C or more | 1% | 4% | 55% | 13% | 18% |
| Hours of play from one tropical storm to the next | 120 | 80 | 30 | 28 | 45 |
| Hours of play from one hurricane to the next | 440 | 360 | 49 | 45 | 85 |
| Hours of play from one sandstorm to the next | 700 | 92 | 39 | 225 | 95 |
| Seasons with a hurricane | 6% | 7% | 42% | 45% | 25% |
| Warmest hours of its sunny weathers | 25 to 28 °C | 28 to 29 °C | 32 to 34 °C | 29 to 32 °C | |

| Now and then | How often | What it is like |
|---|---|---|
| A cold front | In 3 winters of 4 | A band of rain or thunder, then a settled sunny spell in cooler air |
| A heat wave | In more than half of the summers | About three days. Open sky for 58% of the time, 32 °C or more on 85% of its days and 34 °C on 45%, a storm or heavy rain on one in five. On the day behind it there is one in 7 of 10 cases |
| Late summer days | In 4 autumns of 10 | About three days. Open sky for 57% of the time, 32 °C or more on 40% of its days |
| A shower out of an open sky in winter | In almost half of the winters | A short, light one. The other seasons have about two each |

| A season known for being | When | Against the others of its name |
|---|---|---|
| Stormy, calm | Any | In summer 9 stormy days, or 6, instead of 7 |
| Sunny, grey | Any | In summer 41% open sky, or 31%, instead of 36% |
| Foggy | Autumn, winter | Twice the mist and fog: 9% of an autumn, 8% of a winter |
| Showery | Spring, hardly ever summer | 13% short showers instead of 7% |
| Hazy | Summer | 7.5% heat haze instead of 3% |
| Tropical | Summer and autumn of one year | About two hurricanes in that year. The average is 1.3, and a quiet year has 0.7 |
| Electric | Summer, now and then spring, autumn | 8.5% thunder and lightning instead of 5%, and less rain |
| Crisp, mild | Winter | 2.4 cold fronts on average, or 0.8, instead of 1.5 |
| Dramatic | Any | Half as much again of big broken clouds and mixed skies |
| Drizzly | Autumn, now and then winter | 10% drizzle instead of 5% |
| Early, late | Any | Its weather comes 2 to 4 days before the calendar's day, or after it |

About four seasons in ten are known for one of these, three for two, and the rest are like most.

The number of days is the usual one, and in brackets is what eight in ten seasons have. Rain and storms count from 35% of
the sky, sun from half of it, daytime is 8:00 to 20:00. The warmest hours are read from the game's own curves, not
simulated. The sky changes six or seven times a day and is on the move for about a third of the time. A year of 14-day
seasons is about 112 hours of play.

## Examples

All of these but one came up in one simulated run of two years, picked out of 400 because it has cold fronts, a heat
wave, late summer days, hurricanes and seasons with different moods. More than half of all pairs of years lack one of
the first four. The run is from before the sandstorms and the rare sorts of versions came in; the shares of the weathers
are the same since.

### Two years at a glance

One sign for each in-game day, by the strongest weather in it: 🌀 hurricane, ⛈️ a storm or heavy rain at some time, 🌧️ rain
for half of the daytime, 🌦️ an hour of rain or more. Without those, what there was most of in the daytime: ☀️ open sky,
⛅ some clouds or haze, ☁️ overcast, 🌫️ mist or fog.

| Year | Season | Days 1 to 14 |
|---|---|---|
| 1 | A winter like most, with cold fronts (2, 4 and 7) | ☁️ ⛈️ ☀️ 🌦️ ☁️ ⛈️ ⛈️ ⛅ 🌧️ ☀️ ☀️ 🌦️ 🌦️ ⛅ |
| 1 | A showery spring | 🌦️ ☁️ 🌦️ ☀️ 🌦️ ⛅ 🌧️ 🌧️ 🌦️ ⛈️ ⛈️ 🌧️ 🌦️ 🌧️ |
| 1 | An electric, late summer, with a hurricane (14) | ☀️ ⛈️ ⛈️ ⛈️ ☀️ ⛈️ ⛈️ 🌧️ ⛈️ ⛈️ ⛈️ ⛈️ ⛈️ 🌀 |
| 1 | A drizzly autumn, with a hurricane (4 and 5) | 🌦️ 🌧️ ⛈️ 🌀 🌀 🌦️ ⛈️ ⛅ 🌧️ 🌦️ 🌦️ ☁️ ⛈️ ⛈️ |
| 2 | A foggy and grey winter, with cold fronts (9, 10 and 13) | 🌦️ ☀️ ⛈️ ⛈️ ⛈️ 🌦️ ⛈️ ⛈️ ⛈️ 🌦️ ☁️ 🌫️ ⛈️ ☀️ |
| 2 | A spring like most | ⛈️ ☁️ ☀️ ☀️ 🌦️ ☀️ ⛈️ ⛅ 🌦️ 🌦️ ☁️ ☀️ 🌦️ ☀️ |
| 2 | A summer like most, with a heat wave (2 to 5) | 🌧️ ☀️ ☀️ ☀️ ☀️ ⛈️ 🌦️ ☀️ 🌦️ 🌦️ 🌦️ ⛈️ ⛈️ ⛈️ |
| 2 | A sunny autumn, with late summer days (5 to 7) | ⛈️ ⛈️ ⛈️ ⛈️ ☀️ ☀️ ☀️ ⛈️ ⛈️ ⛈️ ⛈️ ⛈️ ⛅ ☀️ |

### Day by day

The times are in-game, and are when the sky begins to turn. A typical change then takes about an in-game hour. The first
weather is the one at midnight. `Clouds + Clear (36%)` is a mix with 36% clear sky. `(23 to 82%)` means that the second
weather grows from 23 to 82% while the mix lasts. Only the example of the cold front names the versions. *Warmest* is
the highest temperature of each day, in °C.

**Winter**

| Year, day | | Warmest | |
|---|---|---|---|
| 1, 11 | Settled and sunny | 27° | Scattered clouds + Clear (22%) → 01:20 Scattered clouds → 03:50 Clear → 13:00 Sunny + Clear (39%) → 15:50 Clear → 19:30 High pressure |
| 1, 5 | Grey and dry by day | 25° | Clouds → 01:20 Clear + Clouds (16%) → 03:20 Scattered clouds → 05:30 Scattered clouds + Sunny (28%) → 07:30 Overcast + Scattered clouds (47 to 33%) → 10:50 Dark overcast → 15:50 Overcast → 20:20 Scattered clouds → 23:00 Clear |
| 2, 12 | In the foggy winter: fog and mist until the afternoon | 28° | Mixed sky → 01:00 Misty → 03:20 Fog → 05:30 Misty → 08:00 Misty + Clear (2%) → 10:30 Misty → 15:00 Sunny → 23:50 Overcast + Sunny (19%) |
| 1, 4 | A cold front, with the versions named: rain, then clear air | 25° | Overcast → 01:20 Drizzle (winter) → 05:20 Rain → 08:00 Clouds → 11:00 High pressure (cool) → 19:10 High pressure (cool) + Sunny (winter) (30%) → 22:20 Clouds |
|  | A shower out of a clear sky, rare in winter (from another run) | 25° | High pressure + Clouds (14 to 64%) → 03:20 Clouds → 06:00 Clear-sky shower → 11:50 Scattered clouds → 15:00 High pressure → 21:10 Clouds → 23:40 Clear + Scattered clouds (31%) |

**Spring**

| Year, day | | Warmest | |
|---|---|---|---|
| 2, 3 | Sunny, clouds in the evening | 25° | Clear → 13:30 High pressure + Clear (57 to 46%) → 16:30 Clear → 19:00 Scattered clouds → 21:30 Overcast → 23:40 Clouds |
| 2, 4 | Sun and clouds by turns | 28° | Clouds → 03:30 Sunny → 08:20 Clouds → 13:40 Sunny → 19:40 Clear → 21:40 Mixed sky |
| 1, 10 | In the showery spring: a shower, with sun before and after it | 27° | High pressure + Scattered clouds (37%) → 03:20 High pressure → 06:00 Clear → 08:20 Light overcast → 12:10 Clear-sky shower → 15:00 Clear + Clear-sky shower (49 to 2%) → 19:10 Sunny + Clouds (21 to 31%) → 22:20 Overcast |
| 1, 8 | The same spring: one shower after the other | 25° | Mixed-sky shower → 01:30 Light overcast → 04:40 Clear-sky shower → 08:40 Shower → 11:40 Clouds → 17:20 Shower → 23:10 Clear-sky shower |
| 2, 7 | Clouds that build up to thunder | 26° | High pressure → 01:00 Misty + High pressure (36%) → 04:50 High pressure → 08:00 Scattered clouds + High pressure (21%) → 09:30 Scattered clouds → 11:40 Dark overcast → 15:20 Thunder → 18:50 Light overcast + Clouds (3%) → 21:40 Light overcast |

**Summer**

| Year, day | | Warmest | |
|---|---|---|---|
| 2, 14 | Hot, and thunder and lightning out of the sun in the evening | 34° | Rain + Shower (27 to 58%) → 05:50 Sunny + Shower (28%) → 09:30 Sunny → 13:50 Heat haze + Sunny (51%) → 16:00 Sunny → 19:10 Thunder and lightning → 21:30 Thunder and lightning + Sunny (21 to 2%) |
| 1, 11 | In the electric summer: a storm, then sun, then lightning | 33° | Thunderstorm → 03:50 Thunderstorm + Sunny (28 to 40%) → 08:50 Sunny + Misty (57%) → 11:00 Sunny + Heavy rain (8%) → 18:00 Thunder and lightning → 20:40 Clear + Thunder and lightning (42%) → 22:40 Clear + Scattered clouds (15%) |
| 1, 14 | A morning with a hurricane mixed into the storms | 32° | Scattered clouds → 00:50 Clear → 04:10 Thunder and lightning + Clear (3%) → 07:10 Tropical storm + Hurricane (59%) → 09:10 Thunderstorm + Hurricane (35%) → 12:50 Thunderstorm + Thunder (47%) → 14:50 Thunder → 17:20 Thunderstorm + Thunder (25 to 2%) → 19:30 Rain + Thunderstorm (16%) → 21:10 Rain |
| 2, 3 to 6 | The last days of a heat wave, and the lightning that ends it | 33°, 34°, 33°, 32° | Sunny → 00:20 Sunny + Clouds (49%) → 01:50 Scattered clouds + Sunny (11%) → 04:20 Sunny + Scattered clouds (37%) → 12:20 Sunny → 15:20 Misty + Sunny (59 to 41%) → 18:30 Clear + Sunny (21%) → *next day* 03:10 Clouds + Clear (59%) → 06:20 Clear → 14:40 Sunny → 18:50 Sunny + Thunder (7%) → 22:30 Sunny → *next day* 02:10 Clouds → 07:20 Sunny → 11:10 Clear + Sunny (43%) → 20:10 Sunny → 23:50 Clear + Heat haze (30%) → *next day* 06:30 Clear → 07:50 Clear + Thunder and lightning (19 to 65%) → 17:20 Rain + Thunder (9%) → 19:40 Rain → 21:40 Overcast |

**Autumn**

| Year, day | | Warmest | |
|---|---|---|---|
| 1, 2 | In the drizzly autumn: soft rain all day, with breaks | 29° | Mixed-sky shower → 04:50 Mixed sky → 10:10 Drizzle → 13:10 Overcast → 16:00 Drizzle → 18:50 Rain → 23:20 Drizzle |
| 1, 7 | Rain for most of the day | 27° | Rain → 06:30 Shower → 09:50 Heavy rain → 17:10 Overcast + Heavy rain (14%) → 19:00 Overcast → 22:30 Clear |
| 2, 3 | A tropical storm in the night, sun from noon | 32° | Tropical storm + Thunderstorm (36 to 25%) → 03:30 Tropical storm → 06:20 Clouds → 08:10 Clouds + Mixed-sky shower (28%) → 09:40 Clouds → 11:50 Sunny → 20:30 Scattered clouds → 23:00 Clouds |
| 1, 4 to 5 | A hurricane from the evening into the night | 29°, 32° | Overcast → 01:10 Clear + Light overcast (44%) → 03:30 Light overcast → 06:10 Fog → 10:20 Drizzle → 12:40 Overcast → 15:10 Rain → 18:20 Hurricane → *next day* 02:40 Overcast + Clear (33%) → 08:20 Overcast + Clear-sky shower (40%) → 11:30 Drizzle + Overcast (23%) → 13:50 Overcast → 16:30 Sunny → 19:40 Clouds + Mixed-sky shower (43%) → 22:50 Mixed-sky shower |
| 2, 5 to 7 | Late summer days | 31°, 32°, 31° | Light overcast → 05:40 Clouds + Light overcast (51%) → 07:30 Light overcast → 09:10 Sunny → 13:50 Scattered clouds → 17:40 Sunny + Scattered clouds (39%) → 19:50 Sunny → 23:20 Scattered clouds → *next day* 02:30 Sunny → 05:40 High pressure → 12:50 Heat haze → 16:50 Sunny → *next day* 01:50 Clear → 09:20 Sunny → 13:20 Sunny + Heat haze (36%) → 17:50 Sunny → 19:30 Clear → 21:10 Clouds → 22:50 Overcast |

## Rules that must hold

1. **What is sure doesn't move.** No update and no setting changes today and tomorrow. Only "New forecast" in the
   app, deleting the state file, or a weather that this game lacks does.
2. **Odds, not hard rules.** Unlikely things stay possible, in every season. Two exceptions: fair and light spells have
   no rain or storm of their own, only in a mix, and the versions made for one season come only in it
   (but winter borrows spring's showers out of an open sky).
3. **Side effects don't change how common a weather is.** Mixes, skies that grow out of each other, versions, redrawn
   days and restless periods leave the shares as the spells' tables and the season have them. `FITTED` in `src/flow.rs`
   makes up for the mixes, and doesn't know the seasons.
4. **Nothing told is made up.** App, alerts and schedule read the plan. Chances are counted with the engine's own rules.
5. **The sky never jumps in plain sight.** All of it fades, and the sun gets its new times when it doesn't show. Only
   loading and dark screens are instant.
6. **Missions keep their weather,** and the game's own sunrise and sunset.
7. **Every state file from 1.0.0 on can be read.** Something new gets a line of its own, and a value for when it is
   missing. The seasons need one line: moods, borders and heat waves follow from the season's number.
8. **The engine makes no game calls.** `brain.rs`, `flow.rs`, `season.rs` and what the app tells are tested without the
   game.
9. **The game's memory is checked first.** Where the bytes aren't those of 1.0.2.1, that feature switches off.
10. **Nothing slow on the script thread.** The app is drawn on a thread of its own, and long work goes in small parts.
11. **Everything the player reads is in English and Italian** (`src/app/words.rs`), worded as a weather service would.

## Where to change what

| To change | Look at | And then |
|---|---|---|
| How likely a weather is in a spell, or by the hour | `base_weight`, `hour_percent` in `src/brain.rs` | The new shares go into the test `each_weather_is_as_common_as_without_all_that`, and `FITTED` in `src/flow.rs` is fitted by simulating until it passes. Raise `ODDS` there, which redraws the draft |
| Which spell comes, and how often | `draw_spell_kind`, `draw_long` in `src/brain.rs` | Raise `ODDS`, simulate |
| What follows what, mixes, storms out of the sun | `src/flow.rs`, `draw_on` and `draw_storm` in `src/brain.rs` | The same as in the first line |
| What a season is like | `Climate::made_of`, `percent`, `tropics`, `Stretch` and, for the moods, `Traits` in `src/season.rs` | `examples/seasons.rs`: what it says goes into `Cycle::against_the_year`, `USUAL`, `usual_share` and `FRONTS` in `src/app/recap.rs` and the tables in `weather.md`. Raise `ODDS`. `FITTED` stays |
| Sunrise and sunset | `sun_at` in `src/season.rs`, `src/sun.rs` | Look at the log's lines "the sun:" in the game |
| How long weathers and fades last | `weather_minutes`, `fade_ms` in `src/brain.rs` | `examples/clock_speeds.rs` |
| The versions of a weather, and how rare a sort is | `GAME_TYPE_NAMES`, `Sort` in `src/brain.rs`, `Traits::of_sort` in `src/season.rs` | A curve in `src/heat.rs`, the names in `weather.md`, raise `ODDS` |
| How sure the days are | `REDRAWN`, `Unrest` in `src/brain.rs` | Never let it depend on the weather: that would make some weathers rarer |
| A setting | `src/config.rs`, `WeatherEvolved.ini` | For the phone: `src/settings.rs`, `src/app/pages/settings.rs`. If the weather goes by it: `Tuning::words` |
| An alert | `src/app/alerts.rs` | Its switch, as a setting. `examples/alerts.rs` counts them |
| A page of Weather+ | `src/app/pages/` | `examples/app_pages.rs` draws them as pictures |
| What is saved | `src/state.rs`, `Saved` in `src/brain.rs` | A test with an old file |

For each change: `cargo test --release`, a line in `CHANGELOG.md`, and the figures and examples here and in `weather.md`
if they moved. `examples/simulate.rs` shows the shares of the time for any settings, without seasons, and
`examples/seasons.rs` those of each season.
