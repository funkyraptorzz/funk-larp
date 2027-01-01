# The weather

How the mod's weather behaves in play. The settings are in the [README](../README.md#settings), the
inner workings in [how-it-works.md](how-it-works.md).

## The spells

| Spell | Share of the time | Weather in it | For example |
|---|---|---|---|
| **Fair** | about 23% (`fair_share`) | Settled: long stretches of sunny, clear or high pressure skies, with scattered clouds, a few clouds, some haze or an early morning mist passing through | High pressure → scattered clouds → sunny |
| **Light** | about 18% (`light_share`) | On the move: sunny, clear, scattered clouds, clouds, sometimes a light overcast, a little haze or mist | Sunny → clouds → sunny |
| **Changeable** | about 34% | Anything from sunny breaks (`sunny_breaks`) to thunderstorms, with mixed skies and showers under an open sky | Sunny → clouds → overcast → sunny → clouds → showers |
| **Storm system** | about 17% | Overcast, a heavy mixed sky, rain, heavy rain, thunder, storms, a rare hurricane; the sun only beside a storm | Overcast → rain → thunderstorm → rain |
| **Long spell** (rare) | about 8% (`long_spells`) | One of three, for half an in-game day to two: *rainy* (drizzle, showers and rain, with short overcast breaks), *grey* (overcast, clouds and mist) or *sunny* (sunny, clear and high pressure skies, with a few clouds); a storm now and then | Drizzle → rain → shower → overcast → rain |

These shares are those of a whole year. Each of the [seasons](#the-seasons) moves them a little its own way.

All of it is the mod's: the game's own weather for the chapter doesn't play in free roam, so a fair
spell is the same in every chapter. Missions keep their own weather.

**Lengths.** A spell lasts 20 to 180 minutes of play, about 75 on average. Within it a weather usually
lasts 8 to 24 minutes (`variance = high`), now and then up to about an hour and a half, storms most of
all. A sunny break in a changeable spell lasts 8 to 16. In a fair spell the open sky lasts 24 to 60
minutes at a time, and what passes through it 8 to 16. The sky is changing for about a quarter of the
time, and settled for the rest. All of this is about: the plan goes by the game's clock, whose hours go by
faster on one day than on the next, and its hours are what stays. An hour that goes twice as fast as it
usually does has half as much of a weather in it. The changes don't get quicker than their shortest, two and
a half minutes, but where the weather itself is soon over.

**What follows what.** A fair or light spell is always followed by a changeable one or a storm system
(unless their shares come to more than half). One stretch of steady rain and storms hardly ever outlasts
about three hours of play, which is a day and a half in the game.

**Long spells.** About once in 10 in-game days a long spell comes: rainy (almost half of them), grey
or sunny. It lasts half an in-game day to a day, one in seven up to two, so it can rain for a day or
two on end. An in-game day is about two hours of play. The weather still changes now and then,
but only among that spell's few (one in a mix may be from outside them, mostly a close one), and a
long rain eases to showers and drizzle in between. Storms and heavy rain come in them too, for about 6% of
the time in a rainy one and 2% in the others. There are never two long spells in a row, and a rainy one
doesn't come next to a storm system.

## The seasons

Winter, spring, summer and autumn follow each other, 14 in-game days each (`season_days`, 4 to 120), and the first is
that of the chapter you are in (`first_season`). They are the mod's own: they go on by themselves, whatever
chapter the story reaches, and missions keep the game's.

A season is a matter of odds. The versions of a weather that the game made for a season come only in it.
Everything else can come at any time of the year: rain, storms and the sun aren't tied to a season, some only
have more of them. (Two kinds of light rain, the showers out of a clear and out of a mixed sky, the game made only for
spring, summer and autumn. Spring's come in winter too, as a rare thing: about once in every other winter, and two or
three times in the other seasons.) Over 4,000 simulated years, with the default settings:

| | Winter | Spring | Summer | Autumn |
|---|---|---|---|---|
| Sunny, clear or high pressure | 43% | 34% | 36% | 26% |
| Clouds and haze | 21% | 24% | 21% | 17% |
| Overcast | 17% | 16% | 13% | 20% |
| Mist and fog | 5% | 3.5% | 1.5% | 4.5% |
| Drizzle and showers | 6% | 11% | 10% | 13% |
| Rain and heavy rain | 5% | 6% | 8% | 11% |
| Thunder and storms | 2.5% | 5% | 10.5% | 8.5% |
| Days of the 14 with a storm or heavy rain | 2 (0 to 5) | 4 (2 to 8) | 7 (4 to 11) | 6 (3 to 10) |
| Storms and heavy rain straight out of the sun | 1.2 | 2 | 3.4 | 1.8 |
| Hours of play from one tropical storm to the next | 120 | 80 | 30 | 28 |
| Hours of play from one hurricane to the next | 440 | 360 | 49 | 45 |
| Hours of play from one sandstorm to the next | 700 | 92 | 39 | 225 |
| Seasons with a hurricane | 6% | 7% | 42% | 45% |
| Its warmest hours | 25 to 28 °C | 28 to 29 °C | 32 to 34 °C | 29 to 32 °C |
| How well the days ahead can be told | best | as usual | as usual | worst |

(The days are the usual number, and in brackets what eight in ten years have. The warmest hours are those of its
own sunny weathers.)

* **No sharp borders.** For a few days around a change the weathers and the odds of both seasons mix. In short
  seasons that is shorter.
* **No two years are alike.** Each season has [a mood of its own](#the-mood-of-a-season).
* **Cold fronts.** In winter most bands of rain or thunder are followed by clear skies in cooler air, and about every
  other one by a long, settled spell of them, now and then in spring and autumn too. Three winters in four have such a
  front, and an alert tells of the first one.
* **Sandstorms.** Now and then a haze is a sandstorm: about one in 95 hours of play, a bit rarer than hurricanes, and
  three in five of them in summer. It comes by day out of a dry sky, lasts about 20 minutes of play, and is never part of a
  mix or next to rain. Hazy seasons and heat waves have more of them, showery and drizzly seasons fewer. They
  take nothing from the other weathers. With `seasonal = 0` there are none.
* **Heat waves.** About every other summer has one, rather a sunny summer than a grey one: some three days in a row
  that are likely to be sunny and very hot, with hardly a storm. Mostly (seven times in ten) there is one on the day
  behind them.
* **Late summer days.** Four autumns in ten have some days in their middle, three or so, that are likely to be
  sunny and warm, before the grey comes back. In long seasons both can come more than once, in short ones they are
  shorter.
* **A time of hurricanes.** They are likeliest from late summer to the middle of autumn, and rare but possible
  in the rest of the year. Over a whole year there is one about every 85 hours of play, and a tropical storm about
  every 45, with other settings for the spells as well. (A year of 14-day seasons is 112 hours of play.) It is an
  average: one year has none, another has three, and [some years are busier](#the-mood-of-a-season) than others.
* **Sunrise and sunset** move by some minutes each day (`sun_times`): from about 7:10 and 17:45 in the middle of
  winter to 6:40 and 20:10 in the middle of summer, the longest day that the game's sky can have in Vice City. How high
  the sun goes, the light, the shadows and the night go along. Missions have the game's own times. The sun isn't seen to
  jump: a new day's times come in the night, when it is deep under the ground, and what has to change at once waits for
  that or for a dark screen. If the game doesn't keep them, its own stay. Near the northern and the southern edge of the
  map the sun can be some minutes earlier or later than Weather+ says, as in the game without the mod.
* **What doesn't change:** how the spells work, how long they and the weathers last, the mixes and the fades.

Today and tomorrow stay as told when the seasons are turned on or off, or get another length: the seasons
count from the days after that. A new length keeps you as far into the season as you are, and another
`first_season` begins the year anew. With `seasons = 0` the odds are the same all year, and every version of a weather
can come in all of it.

### The mood of a season

A season differs from others of its name in eleven ways. Each is drawn anew for every season, mostly mild and now and
then strong, and they combine as they come: an autumn can be foggy, a bit stormy and late, all at once. They are odds
too, on top of the season's own, so a foggy autumn has sunny mornings and a calm summer has storms. Over the years they
even out: each weather is as common as it would be without them.

The season's page in Weather+ says what stands out, the strongest first: "Frequent fog", or, with two things, "High
cloud cover" and "Frequent fog" under each other. It says two at most; whatever else there is still counts. About four
seasons in ten are known for one thing and three for two. The rest is like most, and its page has no such line.

| On its page | What it is like | When |
|---|---|---|
| High storm activity, Low storm activity | 9 stormy days in a summer, or 6; 8 in an autumn, or 5 | Any season |
| Abundant sunshine, High cloud cover | Open sky for 41% of a summer, or 31% | Any season |
| Frequent fog | Misty mornings and foggy nights, twice as many as usual | Autumn and winter |
| Frequent showers | Many short showers with sun in between, for 13% of the time instead of 7% | Spring, hardly ever summer |
| Persistent heat haze | Heavy, hazy heat, more than twice as much as usual, and more sandstorms | Summer |
| High tropical activity | About two hurricanes that year, and tropical storms more often. A quiet year has mostly one or none; the page has no word for it, but the line on hurricanes tells | Summer and autumn, both of the same year |
| Frequent lightning | Thunder and lightning for 8.5% of the time instead of 5%, and less rain | Summer, now and then spring or autumn |
| Frequent cold fronts, Few cold fronts | Many cold fronts, mostly two or more, with clear, cool days behind them; or few, often none, and still | Winter |
| Towering clouds | Big, broken clouds and mixed skies, half as much again as usual | Any season |
| Early onset, Late onset | It comes 2 to 4 days before its first day on the calendar, or after it. The calendar, sunrise and sunset stay as they are | Any season |
| Frequent drizzle | Soft, light rain, twice as much as usual, rather than downpours | Autumn, now and then winter |

The figures are what seasons known for it have, for 14 days and with the default settings. In longer seasons an early
or a late one is up to 9 days off.

## From one weather to the next

* **Nothing is a fixed preset.** Each next weather in a spell is drawn. It moves back and forth
  freely, not in a line, and similar weathers are likelier. Little is ruled out, but some of it is rare.
* **One sky grows out of the other.** When the sky is a mix, the next one mostly keeps one of the two (85% of
  the times): sunny with clouds, then clouds, then clouds with rain. So most changes move the sky by one
  weather, at an even pace.
* **Changes mostly develop.** The sun goes in behind clouds, mist or an overcast, and comes back out of
  clouds or a passing shower. Clouds mostly come before rain, and steady rain mostly eases off first. Once in
  a while they don't.
* **Storms build up slowly, or grow straight out of the sun.** Mostly a storm or heavy rain comes as it should:
  clouds thicken, rain starts, then it thunders. And now and then one grows out of a blue sky, over a part of it at
  first: about every four in-game days in summer, every seven to nine in spring and autumn, every twelve in
  winter. That is an average, and they come at random: some weeks have none, some three.
* **The sun beside a storm.** A storm is mostly seen over a part of the sky, together with the sun, and less often
  over the whole map.
* **The day has a shape.** Mist gathers towards dawn and thins by day, fog forms overnight and is mostly gone
  by mid-morning (10 o'clock; about one day in 150 has some around midday), heat haze hangs over the midday
  hours. Thunderstorms build through the afternoon and fade overnight, showers favour the morning and the
  afternoon, and heavy rain comes in the afternoon.
* **Fair and light spells stay dry.** They have no rain and no storm of their own, only as a part of a mix now
  and then: a storm beside the sun, or a few drops.
* **No two fades alike.** Every change takes its own time, whatever the two weathers are. A typical one takes about
  6 minutes, much like in the game's own cycle: a quarter are quicker, from 2.5 minutes to 4, two thirds take 4 to
  10, and one in nine is a slow one of 10 to 24. One that has further to go, from a mix to a sky with neither of
  its two, takes longer for it. A fade takes half of the time the new weather lasts at most, a slow one two thirds.
  Only for a weather that is over within four minutes it is quicker, down to one minute. `fades = even` always
  takes 45 to 90 seconds.
  The mod moves the sky along a little every frame, so that all of it fades and nothing jumps at the
  end. Only loading in and dark screens are instant.
* **Mixes of two.** About one weather in three is two at once: clouds 60% and overcast 40%, say. Who
  goes with whom is a matter of odds, with nothing ruled out for being odd: mostly a close one, one in
  five a step or two further off, and one in six the sun with a storm or heavy rain. The shares wander while
  the mix lasts, some hardly at all, some so far that the other weather becomes the stronger one. A mostly
  sunny sky is whole, with nothing else in it, for about 70% of the time that it isn't changing. With more
  mixes it is less: 30% with `mixes = 70`.
* **Every version of a weather.** The game has most weathers in several versions: a general one, one for a season, and
  others: cool, thin or thick ones, patchy mist, dense fog, heavy showers. Each time a weather comes, it is one of its versions at random, also in a mix: the general
  one, one without a season in its name, or one of [the season there is](#the-seasons), whatever the chapter. In
  summer and autumn, whose own are the warmest, those come most. The cool ones keep together in spells of cooler air,
  most of the spells in winter and one in seven in summer. Some are rare or have [their hours](#the-rarer-versions).
  How likely each weather is stays the same (`seasonal`). [Their names](#names-of-the-weathers) are below.
* **Lightning.** Thundery weathers add flashes, each at its own pace: now and then in plain thunder,
  closer together in thunder and lightning, and close and steady in a thunderstorm, a tropical storm
  or a hurricane. They start and stop halfway through a fade. In a mix they come further apart, the
  smaller the thundery share.

The game doesn't thicken the sky everywhere at once. It spreads the clouds of the new weather over its
whole map in a fixed order, and the rain falls from the clouds there are. That takes exactly as long as
the fade, and over any one place it is quicker. So with a short fade clouds seem to appear, and with a slow
one you can see them come. The wind moves the clouds all the time, but it doesn't bring the new ones in.

## How it goes with the game

* **It is planned ahead.** The mod draws its weathers for today and tomorrow, writes the plan down and
  keeps to it. The phone's forecast, the schedule and a night's sleep all go by it. The six days behind
  them are a draft: at each midnight some of it may be drawn anew, the last of the days more often than the
  first, and one more day becomes sure. A weather planned for 15:00 comes at 15:00, however fast
  the game's clock runs until then. If that clock is set (a mission, a loaded save), the plan stays at its
  hours as well: the weather goes on to the one planned for then. Back at a time that the mod has been at
  before (a save from then, a mission tried again), the plan is the one from then. Only a jump on by over two
  days, or back by over three hours to a time it hasn't been at since the game was started, leaves out the
  dates: then the weathers planned come at their times of day from there on.
* **Some weeks are easier to foretell than others.** There are steady periods, in which the draft hardly ever
  changes, so that a storm six days ahead can be all but certain. In restless ones it changes at nearly every
  midnight, and anything may still come. No two are alike: some are far steadier than others, they last from
  a few days to two weeks, and one goes over into the next. A day further on is always less sure than the one
  before it. The chances on the phone count with all that. Steady ones are more frequent in winter, restless ones in
  autumn. Else it has nothing to do with the weather, and today and tomorrow are sure in any.
* **The plan outlasts updates and new settings.** What is sure stays as it was told, with its mixes, its versions
  and its fades, and so does the weather there is now. New settings count for the days after it: the draft is
  drawn anew with them. That goes for what you turn off as well: a hurricane that is told for tomorrow
  still comes. With `force`, or with `enabled = 0`, the plan waits. To have it all drawn anew at once, choose
  New forecast in the [settings of Weather+](#settings-on-the-phone), or delete `WeatherEvolved.state` while the
  game is closed.
* **The weather carries on.** Loading a save, a mission setting the time, or restarting the game
  doesn't start it over: it picks up where it was. When you load in, the weather is there straight
  away. The very first time, it starts partway through a spell, so you may load straight into a storm.
* **Missions are left alone.** When a mission sets its own weather, the mod hands the weather back so
  the mission plays with it, and takes over again once the mission has really ended ([how it
  tells](how-it-works.md#missions)). Until then the sky stays as the mission had it, also where the game would
  drop it in one go in front of you. The change from there is one like any other. Where that sky is gone all the
  same, it takes 6 to 8 minutes of play. Over a clear or cloudy sky the clouds build first. The hours of the
  plan stay, so a weather planned for just then can be missing. Side jobs that leave the weather alone keep the
  mod's weather. Loading screens, fades and character switches pause it without undoing anything.
* **A weather left behind is taken back.** If a mission or a script leaves a weather held when it is
  over, the mod fades back to its own. That includes a weather you hold with a menu. Where it could
  still be a mission's, it waits first ([how long](how-it-works.md#missions)).
* **The phone knows.** The Weather app forecasts the mod's weather: the next five hours and tomorrow.
  Of a mix it shows the stronger one. A mission can still hold it up, or move it by setting the clock.
* **It doesn't wait while you sleep.** It moves on with the clock, so you sleep through the rain and
  wake up in the weather the forecast had for that hour. The same goes for anything else that skips
  time in free roam.

## Weather+

The mod's own app is on the phone with PengVIn 0.3.2 or newer: in the place of the game's Weather app if
PengVIn can do that, else beside it. The game's is back when you play without the mod. When the
game is in Italian it is too, and is called Meteo+; else it is in English. The game's app knows one weather
at a time and six moments ahead; this one shows the plan itself.

![Now, Rain, Next 24 hours, Next days and a hurricane warning](weather-plus.jpg)

* **The first page** has the season under the name of the place ("Summer, day 10 of 14"), the weather now with the
  shares of a mix, when the rain stops or the next one starts, the next five hours, the rain of the next six hours,
  the next 24 hours, today and the next seven days, the season, and the wind. Up and Down go from card to card, and
  Accept opens the chosen one. Back goes back, and closes the app on the first page.
* **Rain**: when it stops or starts, on the game's clock and in minutes of play, a chart of the next 24
  hours, and each shower.
* **Next 24 hours**: each weather, and what it is a mix of. A mix of two that say the same (sunny and clear, two sorts of
  showers, thunder with and without lightning) has the name of the stronger one.
* **Next days**: of tomorrow the afternoon in short, the four parts of the day, and each weather from 6:00 on. That
  is sure. Under it are the six days that may still change, each as a whole: what it is mostly like, the most
  and the least degrees, and how likely rain is, and storms or a hurricane if one may come. The chances are
  for the time from 6:00 to 22:00, in tens, and they hold: of ten days told with 60%, it rains on about six.
  A white line tells how likely each day is to stay mostly as told, here and in the list on the first page:
  straight for a day that is sure, with low waves for one that is likely, and the higher they are, the more it may
  change. It has nothing to do with rain: a day can be sure to be wet, or likely wet and still open. The day after
  tomorrow is the surest of the six and the seventh the least. A phrase over them says it for the whole week:

  | It says | How many of the six days change, on average | How often you see it, over a year |
  |---|---|---|
  | Very high confidence | Less than one | 8% of the days |
  | High confidence | One | 19% |
  | Moderate confidence | Two or three | 47% |
  | Low confidence | Three | 17% |
  | Very low confidence | More than three | 9% |

  In winter you see the first two more often, in autumn the last two.
  Where a season changes, "Autumn begins" stands between the days, here and on the first page.
* **Season**: which one it is, how far along, when the next one begins, and what this one is like ("High storm
  activity"), if it is [unlike others](#the-mood-of-a-season). Under it are the highs of its days, how much rain and
  how many storms it has against the whole year (below, near or above the annual average), and how likely hurricanes
  are: a low or a moderate risk, or, in their time, a year of low or high activity. Below, how long the day is, how
  much longer or shorter tomorrow will be, and its way through the year. A card at the end has how the last season
  was, and opens its page. In the first three days of a season the card on the first page says so.
* **Summer summary**: a season that is over, in a line or two ("Abundant sunshine", "1 hurricane", or "Frequent fog"
  if it was known for that and there was more of it than usual; a winter with many cold fronts or few goes by those
  that there were) and day by day, each with the weather it had most of from 6:00 to 22:00 and its warmest hour. A
  hurricane, by night too, makes it a hurricane's day, in red, and the hottest days are marked. From 22 days on there
  is only the weather, and from 36 on only a colour for it. Under them is how many days were sunny, cloudy, rainy and
  stormy, and how many are on average, by the simulation with the default settings. Then come the notable events: a
  heat wave (three sunny days of 32 °C (90 °F) or more on end), the season's high, the low of a winter, the longest
  rainfall, hurricanes, sandstorms. It stays until the next season is over. Only days that were played count, for eight hours
  between 6:00 and 22:00 at least, and there is a page from three of them on. So the first one comes after the season
  that was going on when you put this version in, and may have fewer days. If you change `season_days`, the season you
  are in is counted anew.
* **A hurricane warning** is on top of the first page from a day before the hurricane.

![The next seven days on the first page, tomorrow by the hour, and the days that may still change: in a steady period, and in a restless one](weather-plus-days.jpg)

![The season on the first page, the pages of a summer and an autumn, the last day of an autumn, and the settings of the seasons](weather-plus-seasons.jpg)

![How the last season was: on the first page, on the season's page, the page of a summer and of an autumn, and of a season of 90 days](weather-plus-recap.jpg)

The other pages are tabs at the bottom. LB and RB go from one to the next, on any page. They are L1 and R1 on
a PlayStation pad, L and R on a Switch one, and Q and E on a keyboard. While the app is open the game doesn't get
these presses, so nothing else happens.

![Temperature, Sun and moon by day and by night, Best moments and Alerts](weather-plus-tabs.jpg)

* **Temperature**: the next 24 hours as a line, with the weathers over it and the nights darker, the highest
  and the lowest with their times, and from when it gets a lot warmer or cooler.
* **Sun and moon**: the day, and where the sun and the moon are on their ways over the sky, the east on
  the left and the west on the right. The moon has its own shape and height: small by day, and by night the
  main thing, with the sun under the ground. In the middle is what comes next, sunset or sunrise, also in minutes of
  play. Under it are the moon, how much of it is lit and when it is the fullest, how it looks through the night, and how
  long the day is. The game's own moon (1.0.2.1) never sets: each night it goes from the east over the north to the west
  at the same height. It is the same at the same hour of the next night, but it changes through the night and with the
  seasons: in the middle of summer some 40% of it are lit at midnight and 85% before sunrise, in the middle of winter 77%
  and 97%. For a game whose moon rises, sets and has phases there are the times, the next seven nights and the next new
  or full moon in their place. The game's date is there only with `seasons = 0`: with seasons it would
  tell another time of the year. The moon is there only once the mod has seen that it works out as the
  game's own sky has it, so it may be missing, more so with another version of the game.
* **Best moments** of today and tomorrow, picked from the plan ([below](#best-moments)), at most six for a day.
  If clouds hide today's sunset or stars, it says so.
* **Alerts**: those of today and yesterday ([Alerts](#alerts)).
* **Settings**: see [below](#settings-on-the-phone).

It goes by the same plan as the forecast in the game's app. How heavy the rain is goes by the kind of weather: some of the game's rain weathers
stay dry, more so in a mix, and the app can't know that ("A few drops" is rain that only the weaker weather
of a mix has). In a mission it shows the mission's weather, and the plan as it would go on from there.
Temperatures are those of the hour they stand at, and both they and times are in the units of your game
settings. `phone_app = 0` leaves the app out.

### Best moments

![A day with a storm, one with showers, a hot day with a full moon, and a big moon that comes up](weather-plus-moments.jpg)

There are about four on a day. Where there are more than six, the page has the most special ones: those at the
end of this table.

| Moment | When there is one |
|---|---|
| Top-down drive | Four hours or more without rain or fog between 8:00 and 22:00 |
| Neon on wet streets | Rain by night |
| Stargazing | A clear night |
| Beach weather | Two sunny hours or more between 10:00 and 17:00 |
| Cosy rain | Three hours or more of rain by day, without thunder |
| Lightning show | A thunderstorm |
| Clear or colourful sunrise, clear or colourful sunset | Open sky then, without clouds or with some |
| Mist or fog at dawn | Either of them within two hours of sunrise |
| Sun between showers | Open sky between two rains, or showers from a sky that isn't closed |
| Cool evening walk | A dry evening at least 4 °C (7 °F) cooler than its day, which had 32 °C (90 °F) or more |
| Perfect day | Dry from 8:00 to sunset, sunny for most of it, and below 32 °C (90 °F); the beach and a drive are part of it |
| Calm before the storm | The last dry hour before a thunderstorm |
| Moody city | Fog by night |
| Big clouds at sunset | Open sky at sunset with building clouds in it, instead of a clear or colourful one |
| Moonrise | A big moon that comes up before midnight, with open sky |
| Sea fog at dawn | Sea fog within two hours of sunrise, instead of mist or fog at dawn |
| After the storm, after the rain | Open sky after two hours of rain or more, with thunder or without |
| Lost in the fog | Dense fog by night, instead of the moody city |
| Sunset after the dust | A sunset within six hours after a sandstorm, under an open or hazy sky, instead of a clear or colourful one |
| Full moon night | A clear night with a full moon |

The game's own moon is as good as full (97% lit) only in winter, for some two hours before the morning. In a clear one of
those nights, about six in a winter, that is the full moon night. It never sets, so there is no moonrise with it.

Four of them are rare: big clouds at sunset come about once in 35 in-game days, a night lost in the fog once in 130,
sea fog at dawn once in 160, and a sunset after the dust once in 125. Nothing else is good during a sandstorm.

### Settings on the phone

![Settings, those of the weather and those of the alerts](weather-plus-settings.jpg)

The last tab has the settings that change how it plays, in two lists: the weather and the alerts. Up and
Down go from one to the next, and the strip at the bottom says what the chosen one does. Left and Right change
it, and Accept goes to its next value, or turns it on and off.

| List | What is in it |
|---|---|
| Weather | The seasons, how long they are, which is the first, and whether sunrise and sunset go by them; the time in sunny spells and in sun and clouds, sunny breaks, long spells, hurricanes, how often the weather changes, mixes, how fast it changes, more versions of each weather, and whether it moves on while you sleep |
| Alerts | All of them on or off, how they look, a switch for each kind, and from how many degrees on heat is told |

* **They count without a restart.** For the weather that means the days that may still change: today and
  tomorrow stay as they are told, also what you turn off. **New forecast** on the first page of the
  settings draws all of it anew after the weather now, so that new settings show there too. It asks for a second
  press first, because the old forecast is gone then.
* **They are kept** in your own `WeatherEvolved.ini`: the mod changes the value in its line, and leaves your
  notes, your other settings and their order as they are. A setting that an older file doesn't have is added
  with its note. If the file can't be written, the page says so, and what you changed lasts until you close
  the game.
* **The rest** is in the file alone, such as how long spells last, `force` or `phone_app`.

## Alerts

With Weather+ on the phone, the mod tells you of the weather to come: a picture, the kind of weather and its
hours, for seven seconds, with the phone's sound. With all of them on, there are about seven on an in-game day,
one in 17 minutes of play. If that is too many for you, turn some of them off: those of the temperature, the end
of the rain and clearing skies are one or two of the seven.

| Setting | On | What it tells | When |
|---|---|---|---|
| `alert_hurricanes` | yes | Hurricanes, tropical storms and sandstorms | Up to 8 in-game hours before, and again an hour before |
| `alert_storms` | yes | Thunderstorms | An in-game hour before (5 minutes of play) |
| `alert_heavy_rain`, `alert_rain`, `alert_light_rain` | yes | Rain, by how heavy it is | An in-game hour before |
| `alert_heat` | yes | A day that gets to `alert_heat_from` (32 °C, 90 °F) or more | Two in-game hours before, with the peak |
| `alert_fog` | yes | Fog | An in-game hour before |
| `alert_morning` | yes | The day in a line: its temperatures and weather | When you wake up, or from 7:00 |
| `alert_moments` | yes | The [best moments](#best-moments), but for a drive | 45 in-game minutes before, only the two most special ones of a day |
| `alert_full_moon` | yes | A full moon in a clear sky | 45 in-game minutes before |
| `alert_temperature` | yes | A weather that makes it 4 °C (7 °F) warmer or cooler at once | 45 in-game minutes before |
| `alert_rain_ending` | yes | The end of rain | 45 in-game minutes before |
| `alert_clearing` | yes | Open sky after at least five in-game hours without | 45 in-game minutes before |
| `alert_long_spells` | yes | A long spell | An in-game hour before |
| `alert_tomorrow` | yes | Tomorrow in a line: its temperatures and weather from 6:00 to 22:00, with the rain there is ("Cloudy, some rain") | From 20:00 |
| `alert_storm_ahead` | yes | A thunderstorm that has become likely (55% or more) on one of the days that aren't sure yet, or a hurricane that is possible (25% or more) | From 8:00, once for a day |
| `alert_forecast_changed` | yes | One of the next four days that was told as fine and is rainy now, or the other way round | From 8:00 |
| `alert_season` | yes | A new season, and what it is mostly like. The summary of the last one ("Summer has ended"). The first cold front of a winter | On its first day, from 5:00, and from 10:00 the summary. Up to eight in-game hours before the front, by day |

* **You aren't told twice.** Of a shower that turns into a storm within the hour, only the storm is told. The
  same weather again within two in-game hours isn't told, nor is weather that you slept into. Lightning, and
  the calm before it, are only told as best moments when you have turned the alert of storms off, and a dry
  stretch for a drive is on the page alone: it comes on most days. Fog that begins with "Lost in the fog" or "Sea fog
  at dawn" is told by that name. The end of the rain, a sky that clears and a
  best moment that begins with it are one alert. A day that you were told a storm is likely on isn't told as a changed
  forecast as well, and there is one alert a day at most of the days ahead.
  A restart of the game doesn't tell again what it told of a day.
* **They wait** while a mission runs, while you look at the phone and while the game is paused. There are at least three minutes of
  play between two, but half a minute before a storm or a hurricane.
* **They go by today and tomorrow**, which are sure, so they come true unless a mission takes the sky or
  something sets the clock. Only two of them are about the days that may still change, and say so: a storm that
  is likely has its chance ("Friday, 60% chance"), and a changed forecast may change again.
* **A red dot** is on Weather+ after an alert until you open it. Its Alerts page has those of today and
  yesterday, since you started the game.
* **How they look**: as the phone's own notifications at the bottom right if your PengVIn lets mods
  do that, else as a card of the game's on the right, or in the worst case as a line of PengVIn's.
  `alert_look = card` always takes the card. `alerts = 0` turns all of it off.
* **A settings file of an earlier 1.2.0** has the four that used to be off as `0`, and they stay off with it.
  Turn them on with their switches on the phone, or in the file.
* **On the phone** each of these has a switch too, in the [settings of Weather+](#settings-on-the-phone).

## How often each weather comes

Over 30,000 simulated hours of play with the default settings and `seasons = 0`. A whole year has nearly the same,
only more hurricanes and tropical storms (about every 85 and 45 hours of play, here about every 245 and 50), and
[each season](#the-seasons) has its own share of it:

| Weather | Share | Weather | Share |
|---|---|---|---|
| Clear | 13% | Mist | 2.5% |
| Sunny | 12.5% | Mixed sky | 2% |
| Clouds | 10% | Heavy mixed sky | 2% |
| High pressure | 7% | Thunderstorm | 1.5% |
| Overcast | 7.5% | Heat haze | 2% |
| Scattered clouds | 7% | Thunder | 1.5% |
| Rain | 5% | Thunder and lightning | 1.5% |
| Shower | 4.5% | Clear-sky shower | 1% |
| Light overcast | 4.5% | Mixed-sky shower | 1% |
| Dark overcast | 4.5% | Fog | 1% |
| Drizzle | 4% | Tropical storm | 1% |
| Heavy rain | 3% | Hurricane | 0.1% |

Over the year the sky is open (sunny, clear or high pressure) for about a third of the time, and
rain and storms take about a quarter. For more storms, lower `fair_share` and `light_share`. A mix
counts for its stronger weather. To see the figures for other settings, see
[development.md](development.md#simulating-the-weather).

## Names of the weathers

These are the names that `WeatherEvolved.log` and the schedule file have, and that `force` takes. A weather
alone is its general version, and another one is the weather with its version in brackets: `force = Clear`,
`force = Clear (winter)` or `force = Clear (cool, summer) 60% + Shower (thin, autumn) 40%`.

| Weather | Its other versions |
|---|---|
| Sunny | spring; summer; autumn; winter |
| Clear | spring; summer; autumn; winter; cool; cool, summer; cool, autumn; cool nights, winter |
| High pressure | spring; summer; autumn; winter; cool; cool nights, winter; cool nights, spring |
| Misty | spring; autumn; winter; patchy; patchy, spring; patchy, autumn; patchy, winter |
| Fog | spring; autumn; winter; dense; dense, spring; dense, autumn; dense, winter; sea; sea, spring; sea, autumn; sea, winter |
| Heat haze | summer; autumn; cool; cool, summer; strong; strong, summer; and the sandstorm, by its own name: `force = Sandstorm` |
| Scattered clouds | spring; summer; autumn; winter; cool, summer; cool, autumn; building; building, spring; building, summer; building, autumn; building, winter |
| Clouds | spring; summer; autumn |
| Mixed sky | spring; summer; autumn; winter; cool, summer |
| Light overcast | spring; summer; autumn; winter; thin; cool, summer |
| Overcast | summer; autumn |
| Heavy mixed sky | summer; autumn |
| Dark overcast | none |
| Drizzle | spring; summer; autumn; winter |
| Clear-sky shower | summer; autumn |
| Mixed-sky shower | summer; autumn; heavy; heavy, summer; heavy, autumn; big clouds, spring; big clouds, summer; big clouds, autumn |
| Shower | spring; summer; autumn; winter; thin, spring; thin, summer; thin, autumn; thick, spring; thick, summer; thick, autumn; heavy; heavy, summer; heavy, autumn |
| Rain | spring; summer; autumn |
| Heavy rain | spring; summer; autumn |
| Thunder | summer; autumn; thick, summer; thick, autumn |
| Thunder and lightning | summer; autumn |
| Thunderstorm | summer; autumn |
| Tropical storm | summer; autumn |
| Hurricane | autumn |

Those are all the game has. Its file of weathers names no more, but for the ones of certain missions, and hail, which is
left from an older game: the mod doesn't bring that one. The sandstorm is from there, too.

The versions with anything but spring, summer or autumn in their names, and those of heavy mixed sky, are new in 1.2.0.
To see them one after the other, 20 seconds each, with the name on the screen, use `dev = 1` and `tour = new` (those of
[the table below](#the-rarer-versions)) or `tour = versions` (the others).
Page Up goes on to the next one, Page Down back to the one before.

### The rarer versions

But for dense fog, these come about as often as in the game's own plan, in the seasons their names say, or in any. In a season with a
[mood](#the-mood-of-a-season) that suits them there are more.

| Version | What it is | When it comes | More of it |
|---|---|---|---|
| Misty (patchy) | Mist in places, clear between | Half of all mist | |
| Fog (dense) | Two to three times as dense as fog | About one foggy sky in three, most by night, more than the game has | Foggy seasons |
| Fog (sea) | Fog off the sea | About one foggy sky in three in winter and spring, one in four in the other seasons | Foggy seasons |
| Heat haze (strong) | Thick haze at up to 34 degrees | About two in-game hours of a summer, most in the afternoon; hardly ever else | Hazy seasons, heat waves |
| Sandstorm | Dust and strong wind, with little to see | About one in 95 hours of play, by day, most in summer | Hazy seasons, heat waves; fewer in showery and drizzly ones |
| Scattered clouds (building) | Clouds that grow in the warmth of the day | By day, most in summer | Dramatic and electric seasons |
| Scattered clouds (cool, summer) | A little less hot than others | Summer | |
| Shower (heavy), Mixed-sky shower (heavy) | As much rain as heavy rain has, but the first only near its scattered clouds | Mostly on summer and autumn afternoons | Showery seasons, not drizzly ones |
| Mixed-sky shower (big clouds) | Light showers under big, broken clouds | Spring, summer, autumn | Dramatic seasons |
| Clear and High pressure (cool nights) | The coldest clear skies there are | Winter and spring, from the evening to the morning | Crisp seasons |

Weather+ and the alerts call them by the names of their weathers, but for the sandstorm. Heavy showers under a mixed sky count as heavy rain
in both. Those under scattered clouds are showers like others there, because most places stay dry.

## The schedule

`WeatherEvolved.schedule.txt` is a plain text file beside `WeatherEvolved.state`. The mod writes it
again every 15 seconds and whenever something in it changes. All its times are the game's clock:

```
NOW
  15:06              Changeable: Thunder and lightning, until 15:40 (in 4 min of play)

COMING UP, unless a mission or a loaded save changes it
  15:40              Changeable: Rain                     in 4 min of play
  16:55              Changeable: Clouds 60% + Overcast 40% in 10 min of play
  tomorrow 00:40     Fair: Sunny                          in 1h07 of play

THE PHONE'S WEATHER APP: what it was told, and what then came
  So far: 1 right, 0 right but up to 15 min early or late, 0 wrong, 0 changed by a mission.
  Asked 14:05, weather then: Shower
    in 1 h  15:05              Thunder and lightning, 19°   right
    in 24 h tomorrow 14:05     Sunny, 25°                   not yet

EARLIER: the weather the game showed, newest first
  14:06              Changeable: Thunder and lightning
  14:00              Changeable: Shower
```

* **Coming up** goes a day of the game ahead, as far as the phone does.
* **The phone's app** gets a new entry when you open it, Weather+ or the game's own, and the game's one an
  hour while it stays open. They are for 1 to 5 hours from that minute, and tomorrow is 24 hours on. The weather that came is
  read from the game, not from the mod's plans. The names are the mod's: the app may word them
  differently.
* **Earlier** has the last 60 weathers, a mission's own included. A mix has the share its stronger
  weather had meanwhile, such as `Clouds 51 to 70% + Overcast`.

The file from the last time you played becomes `WeatherEvolved.schedule.previous.txt`.
