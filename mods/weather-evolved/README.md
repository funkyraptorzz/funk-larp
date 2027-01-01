# Weather Evolved

A weather mod that adds seasons to the game, and a weather app on the in-game phone. The forecast in the app is right,
because the mod plans the weather ahead and then sticks to it.

![Weather+ on the phone: a thunderstorm now, the next seven days, the best moments of today, and the moon](docs/readme-weather-plus.jpg)

Normally the game picks its weather by story chapter, and in most playthroughs that means a lot of sun. This mod takes
over the weather in free roam, from the first chapter on. It works out the next days from the season, the time of day and
what the sky is already doing, and the phone reads that same plan. So if the app says rain at six, it rains at six,
unless you're in a mission, because those keep their own weather.

You need Linux and [PengVIn][pengvin] 0.3.2 or newer. It's for story mode only.

**[Download][download]** | [How to install](#install) | [Settings](#settings) | [Changelog][changelog]

It's based on [VarIable Weather Everywhere][original] by **Adstar123**, and I've been changing it since 24 December 2026
([what's new compared to it](#the-original-mod)). If you're on Windows, get the original: this version hasn't been tried
there.

## What it does

* There are four [seasons](#seasons), two in-game weeks each. They have their own weather and temperatures, and the days get
  longer and shorter.
* Every season also gets a random [mood](#moods), so you can have a foggy autumn one year and a sunny one the next.
* The phone gets an app called [Weather+](#the-weather-app) (Meteo+ if your game is in Italian). It has the next 24 hours, the
  next seven days, temperatures, sun and moon, and most of the settings.
* Today and tomorrow in the forecast are fixed, so you can plan around them. The days after that can still change, and the
  app shows how sure it is about each one.
* You get [alerts](#alerts) before rain, storms, heat or fog, and hours before a hurricane.
* The app also lists the [best moments](#best-moments) of the day, like a good sunset or a clear night for stargazing.
* Weather changes slowly. Clouds usually build up before it rains, and a typical change takes about 6 minutes of play. Now
  and then a storm does come straight out of a blue sky.
* It uses all 139 weathers the game has for free roam, plus its sandstorm. About one in three is a mix of two, for example
  a storm over part of the sky with the sun next to it.
* The weather moves on when you sleep, and it picks up where it was when you load a save or restart the game.

## Seasons

![A winter, a summer and an autumn in Weather+, and the summary of a summer](docs/readme-seasons.jpg)

A season is 14 in-game days, which is about 28 hours of play. You start in the season of your story chapter, and after
that they just follow each other.

| Season | What it's like | Time with open sky | Stormy days of 14 | Daytime highs |
|---|---|---|---|---|
| Winter | Mostly fair and predictable. Sometimes a cold front comes through: a band of rain, then clear, cool days | 43% | 2 | 25 to 28 °C |
| Spring | Mild, with showers and sun in between | 34% | 4 | 28 to 29 °C |
| Summer | Hot, with sudden storms. Some years have a heat wave | 36% | 7 | 32 to 34 °C |
| Autumn | The wettest one, often grey and harder to predict. Some years it stays warm and sunny for a few days in the middle | 26% | 6 | 29 to 32 °C |

The numbers are averages from 4,000 simulated years, and a stormy day is one with a storm or heavy rain at some point.

These are only odds. You can still get a storm in winter or two sunny days in a row in autumn, it's just less likely.
One season also blends into the next over a few days.

Hurricanes come mostly from late summer to mid autumn. Over a whole year it's about one every 85 hours of play, so they
stay rare. Sandstorms are a bit rarer than that, and most of them come in summer.

Sunrise and sunset move too. In the middle of winter the sun is up from 7:10 to 17:45, in the middle of summer from 6:40
to 20:10.

You can change how long the seasons are and which one comes first, or turn them off.

### Moods

With just four seasons, every summer would feel like the last one. So each season also gets a random mood. There are eleven things that can vary, and a season can have more than one of them. The season's page in the app
says what stands out this time. Some examples:

| In the app | What it means |
|---|---|
| High tropical activity | About two hurricanes that year, and more tropical storms |
| Frequent lightning | More thunder and lightning, less rain |
| Frequent fog | Twice as many misty mornings and foggy nights |
| Frequent cold fronts | A winter with more rain bands, and clear, cool days after them |
| Persistent heat haze | Hazy, heavy heat in summer, and more sandstorms |
| Abundant sunshine / High cloud cover | A sunnier or a greyer season than usual |
| Early onset / Late onset | The weather of the season comes a few days early or late |

About three seasons in ten are average and don't stand out for anything. The full list is [here][moods].

This is one simulated year, with an icon for each day:

| Season | Mood | Days 1 to 14 |
|---|---|---|
| Winter | average | 🌦️ ☀️ ☀️ ☀️ ⛅ 🌦️ ☀️ ⛈️ 🌦️ ⛈️ 🌦️ 🌦️ 🌦️ ⛈️ |
| Spring | Late onset | 🌦️ 🌦️ 🌦️ 🌦️ ⛅ ☀️ 🌧️ ☀️ 🌦️ 🌦️ ⛅ ⛈️ ⛈️ ⛅ |
| Summer | High tropical activity, early onset | 🌦️ ⛈️ ⛈️ ☀️ ⛅ ⛈️ ⛈️ 🌀 🌧️ ☀️ 🌧️ ☀️ ⛈️ ⛈️ |
| Autumn | Abundant sunshine, high tropical activity | ☁️ ☀️ 🌦️ ⛅ ☀️ ☀️ ⛈️ ⛈️ ⛈️ 🌧️ ⛈️ ⛈️ 🌦️ ⛈️ |

🌀 is a hurricane, ⛈️ a storm or heavy rain at some point, 🌧️ rain for most of the day and 🌦️ at least an hour of rain. Each
day gets the icon of its worst weather, so there can be plenty of sun on a ⛈️ day.

## The weather app

![A hurricane warning, the temperature of the next 24 hours, the alerts and the settings](docs/readme-tabs.jpg)

Weather+ sits next to the game's own Weather app on the phone, or replaces it if your PengVIn can do that. You switch tabs
with LB and RB (L1 and R1 on a PlayStation pad, Q and E on a keyboard).

| Tab | What it has |
|---|---|
| Weather | The weather now and what it's a mix of, when the rain stops or the next one starts, the next 24 hours, the next seven days, the season, and a warning a day ahead of a hurricane |
| Temperature | The next 24 hours as a line, with the highest and the lowest |
| Sun and moon | Where they are in the sky, sunrise and sunset, how long the day is, and how the moon looks through the night |
| Best moments | The best of today and tomorrow |
| Alerts | The ones from today and yesterday |
| Settings | How the weather plays, and a switch for each kind of alert |

The little line next to each of the seven days shows how sure that day is. A straight line means it's fixed, and the wavier
it gets, the more the day can still change. When a season ends you also get a summary of it, day by day.

The pictures on this page are drawn by the app's own code, with example weather.

### Best moments

Since the plan is known, the app can look through it for things you might want to be outside for, and tell you when. There
are 21 kinds and you'll see about four a day. Beach weather, a top-down drive or a clear sunset come up a lot. You can also
get neon on wet streets, a lightning show, the calm before a storm, or sun between two showers.

A few are rare. Big clouds at sunset come about once in 35 in-game days, a sunset after a sandstorm once in 125, a night of
really dense fog once in 130 and sea fog at dawn once in 160.

[Here][moments] is the whole list, with what each one needs.

### Alerts

You get a short alert about an in-game hour before rain, storms or fog, and up to eight hours before a hurricane. There
are also alerts for hot days, for the end of the rain, for tomorrow's weather, for a new season and for the best moments
of the day. If a storm is likely later in the week you get that with its chance, like "Friday, 60% chance".

They wait while you're in a mission. If some of them bother you, you can turn off [each kind][alerts] on its own.

## How it works

The weather comes in spells that last 20 minutes to 3 hours of play. A spell decides which weathers are likely:

| Spell | Share of the time | What it's like |
|---|---|---|
| Fair | about 23% | Long sunny or clear stretches, with a few clouds or some haze passing through |
| Light | about 18% | Sun and clouds by turns |
| Changeable | about 34% | Anything from sunny breaks to thunderstorms |
| Storm system | about 17% | Overcast, rain, thunder, storms, now and then a hurricane |
| Long spell | about 8% | Rare: rain, grey skies or sun for half an in-game day to two |

Within a spell, each next weather is drawn at random, weighted by the season, the hour and the sky before it. That's why
mist tends to come towards dawn and thunderstorms in the afternoon. All of it goes into a plan several days long that
follows the game's clock, and the app, the alerts and sleeping all use that plan.

The mod then moves the game's own weather along the plan a little every frame. When a mission sets its own weather, the mod
lets go, and afterwards it fades back to the plan.

As an example, here is one simulated summer day with a high of 34 °C, and when the sky starts to change:

> Thunder and rain → 02:10 Thunder → 05:20 Dark overcast → 07:30 Clouds → 10:50 High pressure and clouds → 15:40 Clouds →
> 17:00 Sunny → 18:30 Sunny, and a thunderstorm that grows out of it → 22:20 Thunderstorm

The docs have more days like this in the [overview][overview], all the details about [the weather][weather], and
[what the mod does inside the game][how].

## Install

You need Linux and [PengVIn][pengvin] 0.3.2 or newer. Older versions that support native mods will run the weather too, but
without Weather+ and the alerts.

1. [Download][download] `WeatherEvolved-<version>-pengvin.zip`, unpack it and copy the `WeatherEvolved` folder into your
   mods folder.
2. Turn the mod on in **PengVIn Launcher → Mods** (new mods start off).
3. If your PengVIn has a stuck weather watchdog, turn it off (`weather_watchdog = false` under
   `[title]` in PengVIn's config). It lets go of any weather held for two minutes, which is what this
   mod does.
4. Start the game and open Weather+ on the phone.

The alerts show up as cards on the right of the screen, or as notifications on the phone itself if your PengVIn lets mods
do that.

**To update**, replace the files in that folder, but keep your own `WeatherEvolved.ini` if you
changed it, since the one in the ZIP has the default settings. Settings that are missing from your file just use their
default. The planned weather stays as it was ([when it doesn't](#settings)).

**From VarIable Weather Everywhere**, or a version of this mod up to 1.1.0, which still had that name: copy your
`VarIableWeather.ini` into the `WeatherEvolved` folder as `WeatherEvolved.ini` if you want to keep your settings. Then
delete the `VarIableWeather` folder, or the new mod stays off, and turn the new one on as in step 2. The planned weather
starts over this one time.

**To uninstall**, delete the `WeatherEvolved` folder, and `.pengvin/data/WeatherEvolved/` in the
mods folder.

On Windows, use [the original mod][original]. The code for it is still in here, but this version
[hasn't been built or tried there][windows].

## Settings

Most of what you'd want to change is in the last tab of Weather+, and works without a restart
([more on that][phone-settings]). Everything is also in `WeatherEvolved.ini` in the mod's folder, with a note on each
setting. If you edit the file, restart the game afterwards.

Today and tomorrow are already planned and stay that way when you change settings or update the mod. New settings count
for the days after, and that includes turning things off, like hurricanes or the seasons. If you want everything drawn
again right away, pick New forecast in the settings of Weather+, or delete `WeatherEvolved.state` ([where it is](#files))
while the game is closed.

<details>
<summary><b>All settings</b></summary>

| Setting | Default | |
|---|---|---|
| `enabled` | `1` | `0` turns the whole mod off. |
| `fair_share` | `25` | Percent of the time in fair spells, leaving out the long spells. For more storms, lower this and `light_share`. |
| `light_share` | `20` | Percent of the time in light spells, leaving out the long spells. `0`: none. |
| `sunny_breaks` | `normal` | Sun in changeable spells: `off`, `few`, `normal` or `many`. |
| `spell_minutes_min`, `spell_minutes_max` | `20`, `180` | How long a spell lasts, in real minutes of play. (`10` and `90`, from a settings file up to 1.0.0, count as these.) |
| `long_spells` | `rare` | `off`, `rare` (one in about 10 in-game days) or `sometimes` (one in about 4). |
| `variance` | `high` | How restless the weather is: `low` (each lasts 12 to 32 minutes, few storm systems), `medium` (10 to 28), `high` (8 to 24, storm systems often) or `extreme` (6 to 16, storm systems half the time). |
| `fades` | `varied` | How long a change takes: `varied` (2.5 to 24 minutes, a typical one about 6) or `even` (always 45 to 90 seconds). |
| `mixes` | `33` | Percent of the weathers that are a mix of two. `0`: none. |
| `hurricanes` | `1` | Now and then a hurricane in a storm system: with the seasons about one in 85 hours of play. |
| `seasons` | `1` | The mod's own [seasons][seasons]. `0`: the same odds all year. |
| `season_days` | `14` | How many in-game days a season lasts, 4 to 120. |
| `first_season` | `chapter` | The one it begins with: that of your `chapter`, `winter`, `spring`, `summer`, `autumn` or `random`. Changing it begins the year anew. |
| `sun_times` | `1` | Sunrise and sunset by the seasons. `0`: the game's own times. |
| `seasonal` | `1` | The seasonal, cool, thin and thick versions too. `0`: the general ones only. |
| `rain_fix` | `0` | `1`: for a game where rain weathers bring clouds but no rain. Under PengVIn it rains without it. |
| `phone_forecast` | `1` | The phone's Weather app forecasts the mod's weather. `0`: the game's own forecast. |
| `phone_app` | `1` | The mod's own app on the phone, Weather+. `0`: no such app. |
| `alerts` | `1` | Alerts of the weather to come, with Weather+. `0`: none. The settings under it have a switch for each kind, from how many degrees on heat is told, and how they look ([the alerts][alerts]). |
| `sleep` | `1` | The weather moves on while you sleep or skip time. `0`: it waits for you. |
| `schedule` | `1` | Keep a readable [schedule](#files) of the weather. `0`: no such file. |
| `force` | `none` | One weather all the time, such as `Thunderstorm` or `Shower (thin, summer)` ([all names][names]), or one mix, such as `Clouds 60% + Overcast 40%`. The plan waits until it is `none` again. |
| `dev` | `0` | [Development mode][development]: keys to change the weather, and a detailed log. |

</details>

## Files

<details>
<summary><b>The mod's files, its log and the weather it keeps</b></summary>

All of these are in the mods folder:

| File | |
|---|---|
| `WeatherEvolved/WeatherEvolved.ini` | The settings. |
| `.pengvin/logs/` | The mod's log. Look there first if something seems off, and [read this](#reporting-a-problem) before you share it. |
| `.pengvin/data/WeatherEvolved/WeatherEvolved.schedule.txt` | The weather now, to come and before, and what the phone was told against what then came ([how to read it][schedule]). |
| `.pengvin/data/WeatherEvolved/WeatherEvolved.state` | Where the weather was and what is planned. Updates and new settings leave it as it is. Delete it, with the game closed, to start the weather afresh. |
| `.pengvin/data/WeatherEvolved/WeatherEvolved.alerts` | Which alerts were told for whole days, so that a restart doesn't tell them again. |
| `.pengvin/data/WeatherEvolved/WeatherEvolved.days` | What the weather was like in this season and the last one, for the summary of a season in Weather+. |

</details>

## Known limits

* If a mission sets exactly the weather the mod is already holding, the mod can't tell, and its next change goes over the
  mission's weather.
* If a mission only holds a weather while the mod is in the middle of a fade, the sky cuts to it.
* If you load an older save, from a day the mod hasn't been in since you started the game, the planned weathers come at
  the right time of day but not on the right date.

## Reporting a problem

Open an [issue][issues] and attach the mod's log from `.pengvin/logs/` in your mods folder. Before you post it, take your
user name out: some lines have the full path of your mods folder, like `/home/yourname/...`. Do the same with any other log
you attach.

## The original mod

This wouldn't exist without [VarIable Weather Everywhere][original] by **Adstar123**. The weather in spells, the storm
systems, stepping aside for missions, carrying on after a restart and the groundwork inside the game all come from there.
This version started from its 0.2.3 and has had its own version numbers since 1.0.0.

What's new here:

* the seasons, with moving sunrises and sunsets
* fair, light and long spells, so that the mod makes all the weather in free roam (in the original, fair spells hand it
  back to the game)
* ten more kinds of weather, all their versions, and mixes of two
* slow fades that move the whole sky and each take their own time
* the plan for the days ahead, which the phone's forecast and sleeping use
* Weather+ and the alerts

Details are in the [changelog][changelog].

## Building

On Linux you need only Rust. `scripts/package.sh` runs the tests, builds the library and puts the mod's folder and
its ZIP in `dist/`. [Development][development] has the rest.

## Credits

* **Adstar123** made [VarIable Weather Everywhere][original] (GPL-3.0-or-later), which this is built on.
* **hlriffel** wrote its Linux library for PengVIn, and **Coalmeow** the more realistic weather inside
  the spells (the original's pull request 7).
* **AndreaChiacchia** made this version, with Claude Code.

The original builds on, and so does this:

* **VIper community Weather Fix** (GPL-3.0-or-later, github.com/viper-mods/mod-weather-fix): the
  season commands, and the chapter season table it credits to the authors of a PS5 "Weather fix" patch
  (ZiZc3, TaPiOn-, idarius). Its former v0.1 dynamic weather (mission handling, weather kinds), and
  its notes on how 1.0.2.1 hands blends back to the cycle, shaped how blends are driven and held here.
* **VIper** (GPL-3.0-or-later, github.com/viper-community/viper): the verified 1.0.2.1 layout (engine
  sites, the weather and script thread tables, the mission controller's script hash) and the command
  signatures.
* **ViceHook** by Ethan Aldrich (MIT, github.com/0x000NULL/vicehook): finding the image under the
  layer, binding commands by their IDs, and ticking from `PLAYER_PED_ID`.
* **Larp Universal Rain Fix** by KetcappDev (MIT, github.com/KetcappDev/Larp-Universal-Rain-Fix): why
  the rain weathers don't rain (their presets are dry), the type and preset layout, and which of the
  game's presets each rainy kind takes.
* **VODKA's Rain Fix** (GPL-3.0-or-later, github.com/skuza-oss/vodka, #2326 by kGierek, from Enlil's
  fix): the kinds it covers, and giving the game's presets back in missions.
* **MinHook** by Tsuda Kageyu (BSD-2-Clause), via the `minhook` crate (MIT).

Weather+ is drawn with **tiny-skia** (BSD-3-Clause), **ttf-parser** and **zune-jpeg** (MIT), in the font
**Inter Tight** (SIL Open Font License). Their licences are in `THIRD-PARTY.txt`.

## Licence

GPL-3.0-or-later, as the original (see [LICENSE][licence]).

Offline story mode only. This contains no game files or game code.

[original]: https://github.com/Adstar123/VarIable-Weather-Everywhere
[download]: https://github.com/AndreaChiacchia/weather-evolved/releases/latest
[pengvin]: https://radicle.network/nodes/oak.radicle.garden/rad%3Az2K8fticzSEZb5PF9YDFk2GHY3V3b
[overview]: https://github.com/AndreaChiacchia/weather-evolved/blob/main/docs/overview.md
[weather]: https://github.com/AndreaChiacchia/weather-evolved/blob/main/docs/weather.md
[seasons]: https://github.com/AndreaChiacchia/weather-evolved/blob/main/docs/weather.md#the-seasons
[moods]: https://github.com/AndreaChiacchia/weather-evolved/blob/main/docs/weather.md#the-mood-of-a-season
[moments]: https://github.com/AndreaChiacchia/weather-evolved/blob/main/docs/weather.md#best-moments
[alerts]: https://github.com/AndreaChiacchia/weather-evolved/blob/main/docs/weather.md#alerts
[names]: https://github.com/AndreaChiacchia/weather-evolved/blob/main/docs/weather.md#names-of-the-weathers
[schedule]: https://github.com/AndreaChiacchia/weather-evolved/blob/main/docs/weather.md#the-schedule
[phone-settings]: https://github.com/AndreaChiacchia/weather-evolved/blob/main/docs/weather.md#settings-on-the-phone
[how]: https://github.com/AndreaChiacchia/weather-evolved/blob/main/docs/how-it-works.md
[development]: https://github.com/AndreaChiacchia/weather-evolved/blob/main/docs/development.md
[windows]: https://github.com/AndreaChiacchia/weather-evolved/blob/main/docs/windows.md
[issues]: https://github.com/AndreaChiacchia/weather-evolved/issues
[changelog]: https://github.com/AndreaChiacchia/weather-evolved/blob/main/CHANGELOG.md
[licence]: https://github.com/AndreaChiacchia/weather-evolved/blob/main/LICENSE
