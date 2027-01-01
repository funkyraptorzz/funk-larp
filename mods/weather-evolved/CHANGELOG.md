# Changelog

## Unreleased

### Improvements

- The docs and the settings file tell what a PengVIn has to be able to do for the phone's notifications and the help for
  LB and RB, and how to share the mod's log without your user name in it (#28).
- The ZIP of a release is built from exactly the versions in `Cargo.lock`, and GitHub's key is only there for the step
  that uploads it (#28).

## 1.2.0 (29 December 2026)

**The mod is called Weather Evolved now**, and its folder and files have that name. PengVIn takes it for a new mod:

1. Delete the old `VarIableWeather` folder from your mods folder. Before that, copy your `VarIableWeather.ini` into the
   new folder as `WeatherEvolved.ini` if you want to keep your settings.
2. Turn on Weather Evolved in **PengVIn Launcher → Mods**.

The weather planned starts afresh, this once. If the old mod is still on, the new one stays off and says so (#24).

### Features

- Seasons of the mod's own: winter, spring, summer and autumn follow each other, 14 in-game days each, from that of
  your chapter on. Their own versions of the weathers come only in them, and everything else can come at any time:
  they shift the odds. Winter has the most sun, few storms, and now and then a cold front with clear, cool days behind
  it. Summer has a storm about every second day, often straight out of the sun, and now and then a heat wave of some
  days. Autumn is the wettest and the hardest to foretell, some with a few warm, sunny days in the middle. Hurricanes
  and tropical storms are likeliest from late summer to the middle of autumn, and come more often than before: over a
  year about every 85 and every 45 hours of play. Each season goes over into the next in a few days, and each
  has a mood of its own, so that no two years are alike. The spells, how long the weathers last and the mixes are as
  before, and today and tomorrow stay as told. New settings: `seasons`, `season_days` and `first_season`,
  also on the phone (#24).
- The mood of a season is out of eleven things that combine as they come: it can be stormy or calm, sunny or grey, foggy,
  showery, hazy, tropical (a busy year for hurricanes, or a quiet one), electric (thunder and lightning rather than
  rain), crisp or mild (many cold fronts or few), dramatic (big, broken clouds), drizzly, and come some days early or
  late. They are odds, mostly mild, and even out over the years. The season's page in Weather+ tells the one or two that
  stand out ("High cloud cover", "Frequent fog"), and so does the summary of the last season (#24).
- The changes from one weather to the next take longer: a typical one about 6 minutes of play, as in the game's own
  cycle (it was about four and a half). Each still takes its own time, from 2.5 minutes to 24. How long the weathers
  last and how often each comes stay the same (#24).
- Sunrise and sunset move with the seasons, a few minutes each day: from 7:10 and 17:45 in the middle of winter to
  6:40 and 20:10 in the middle of summer (`sun_times`). Missions have the game's own times. The log tells what
  becomes of them, in lines that begin with "the sun:" (#24).
- Weather+ has the season under the name of the place, a page for it (how far along it is, what this one is like, how
  much rain and storms to expect, how the days get longer or shorter), and "Autumn begins" between the days ahead. An
  alert tells of a new season on its first morning, and one of the first cold front of a winter (`alert_season`). With
  seasons, the sun and moon page has the day of the week without the game's date (#24).
- Weather+ has a summary of the last season: each of its days, how many were sunny, cloudy, rainy and stormy against
  the average, and notable events, such as a heat wave, the season's high, the longest rainfall or a hurricane. A card
  at the end of the season's page opens it, and on a season's first day an alert has it in short ("Summer has ended").
  The first one comes when the season you are in is over (#24).
- Alerts of the weather to come, as notifications of the phone at the bottom right: hurricanes, thunderstorms,
  heavy rain, rain, light rain, extreme heat, fog, the day's weather in the morning and tomorrow's in the evening,
  the best moments, a full moon, sudden changes of temperature, rain that stops, clearing skies and long spells.
  Of the days that aren't sure yet, they tell when a storm or a hurricane has become likely, and when a fine day
  has turned into a rainy one, or the other way round. In English and Italian, with a switch for each (`[alerts]`
  in the settings file). The notifications need a PengVIn that lets mods show them; with any other they are cards on
  the right (#18, #22).
- Weather+ has a red dot after an alert until you open it, and a page with the alerts of today and
  yesterday (#18).
- Weather+ has tabs at the bottom, changed with LB and RB (L1 and R1 on a PlayStation pad), or Q and E on a
  keyboard, which the game doesn't get while the app is open: the weather, the temperature of the next 24 hours
  as a line, the sun and moon on their ways over the sky with the game's date, the best moments of today and
  tomorrow, and the alerts. Sunset and sunrise have moved from the first page to the sun and moon. With
  a PengVIn that can do that, the game's help of buttons names the two while the app is open (#19, #22, #26).
- The best moments are of 21 kinds: a drive, neon on wet streets, stars, the beach, cosy rain, lightning, sunrise,
  sunset, mist at dawn, sun between showers, a cool evening after a hot day, a perfect day, the calm before a
  storm, fog in the city, moonrise, the sky after a storm, a full moon, and four rare ones: big clouds at sunset,
  sea fog at dawn, a night lost in thick fog, and the sunset after a sandstorm. A day has its six most special ones (#19, #22, #26).
- The next seven days in Weather+: the card at the end of its first page has them, and opens tomorrow as before,
  and six days that may still change, each less sure than the one before it. They have what the day is mostly
  like, its degrees, how likely rain, storms or a hurricane are, and a line for how sure the day is: calm for a sure
  one, wavy for one that may change. A phrase says it for the whole week, from "Very high confidence" to "Very
  low confidence". The chances hold: they are counted by playing the days ahead over and over (#22).
- The weather is planned further ahead: today and tomorrow for sure (it was about a day), and six more in-game days
  as a draft, some of which may change at midnight. How often each weather and each spell comes stays the same.
  How much changes goes up and down over the days: in steady periods even a storm six days ahead is all but
  certain, in restless ones little is, and no two of them are alike (#22).
  New settings now show after the days that are sure, also what they turn off (it was gone at once), or right away
  with "New forecast". The plan of an older version is taken over as it is (#22).
- One sky grows out of the other: after a mix, the next sky mostly keeps one of its two weathers (85% of the times,
  it was 13%). So changes move the sky at a more even pace, and one that has further to go takes longer. Each weather
  is as common as before (#22).
- Storms and heavy rain can grow straight out of the sun, about every seven or eight in-game days: none in some
  weeks, three in others. Storms are seen beside the sun more often than over the whole map, and Weather+, the best
  moments and the alerts tell of them. They come now and then in long spells too. Rain, sun and fog keep fewer hard
  rules, only odds: some fog lasts past the morning, once in a long while. Fair and light spells still have no
  rain of their own (#22).
- 30 more versions of the weathers: the game's winter ones, its cool, thin and thick ones, and a second light
  overcast. They come at random, alone and in mixes, like the seasonal ones, those for a season only in it, and
  each weather is as common as before. Where the phone has no icon, words or temperature for a version, it shows those of a near
  one. `tour = versions` in development mode shows them one after the other (#22).
- The last 32 weathers of the game that the mod didn't have: patchy mist, very dense fog, sea fog, very strong haze,
  clouds that build by day, heavy showers, showers under big clouds, cool nights, and summer's cool scattered clouds.
  They are versions of the weathers there are, alone and in mixes, so each weather is as common as before. The rare
  ones are rare, about as in the game's own plan, some keep to their hours of the day, those for a season come only in
  it, and a season's mood brings more of those that suit it. Weather+ and the alerts tell of heavy showers under a mixed
  sky as heavy rain; those under scattered clouds only rain near one, and are told as showers. `tour = new` in
  development mode shows them, and Page Up and Page Down go on and back in any tour (#26).
- Sandstorms: about one in 95 hours of play, a bit rarer than hurricanes, mostly in summer. One comes by day in place of a
  heat haze, out of a dry sky and never next to rain, so all other weathers are as common as before. Hazy seasons
  and heat waves have more. Weather+ has its name, a picture and a sky for it, the alerts tell of it up to 8 in-game hours before and
  again just before (with `alert_hurricanes`), and the sunset after one is a best moment (#26).
- Settings on the phone, as the last tab of Weather+: how much sun there is, mixes, how often and how fast the
  weather changes, long spells, hurricanes, and a switch for each kind of alert. They count without a restart,
  and go into your settings file, which keeps its notes and all other lines. "New forecast" draws the weather
  to come anew with them (#21).

### Fixes

- A settings file with letters of another encoding in its notes (from an old editor on Windows, say) is read. It
  was taken for missing, and written over with the defaults (#21).
- The schedule file tells what Weather+ showed and what then came. It had only the game's Weather app,
  which is hidden while Weather+ is in its place (#18).
- When the game slowly goes back to its own schedule after a mission, the mod stops that and keeps the mission's sky.
  From there it changes to the planned weather as slowly as at any other time (#26).
- Alerts wait while the game is paused. One that came in the pause menu was a card, and after a second one all were
  cards until the next start of the game (#26).
- The sun no longer jumps when a mission puts the game on another part of its season. The new day of the sun waits for
  the night or a dark screen (#26).
- No jump of the sky or the sun just after a save is loaded. In saves whose clock the game moves at the very end of the
  loading, the mod's weather came two seconds after the first picture, and the sun's day a few more (#26).
- When a mission sets the clock forward and then back on the same date, the season no longer runs a day ahead (#26).
- Weather+ no longer gives both weathers of a mix the same name, such as "Temporale 62%, Temporali 38%" for a
  thunderstorm with a tropical storm. Two that say the same to a reader (sunny and clear, two sorts of showers, thunder
  and thunder with lightning) are told as the stronger one. A mix also stays one row when its other weather becomes the
  stronger one (#26).

## 1.1.0 (26 December 2026)

- The plan keeps its hours of the game's day. The game's clock runs at another speed from one hour to the
  next (1.2 to 8 seconds a minute), and the same hour from one day to the next. The plan went by minutes of
  play, so everything still to come moved to other hours when that speed changed. Now the hours stay, and
  the minutes of play give way. A weather is drawn to last minutes of play by how fast its hours usually go,
  also those not timed yet, and no change gets quicker than before (#17).
- A loaded save or a mission that sets the game's clock leaves the plan at its hours too. With a save loaded or
  a mission tried again, the plan is the one from that moment. And a restart of the game no longer moves some
  of the hours by a few minutes (#17).
- A game's clock that a mission stops, slows down or runs fast moves no planned weather. While it stands
  still, the weather waits, and only goes on by itself after 15 minutes of play (#17).
- After a mission the mod waits until the game's clock runs by itself again. It took over in the last part of
  one, where the mission's flag is off already (#17).
- When the game drops a mission's own sky as the mission ends, the mod puts it back at once, keeps it as it is,
  and then changes to the planned weather as slowly as at any other time. Where it can't, the first change
  takes 6 to 8 minutes of play (#17).
- A change of the mod's no longer begins over one that a mission has just begun, or under one that it still has
  running as it ends (#17).
- The log has the time of day on each line, and tells of weather changes that something else lays over the
  sky (#17).
- Scripts that reset the weather again and again no longer turn mixes and slow changes off until the next
  start of the game (#17).
- The phone always has an icon and a temperature for the mod's weather. The light overcast that the mod
  used is one the phone knows nothing about: its home screen, the game's Weather app and Weather+ showed 0
  degrees and no icon in it. It is the game's other light overcast now, and at the start the mod leaves out
  any weather that the phone has no icon for. The log lists the icons (#16).
- Weather+ is in Italian when the game is, and is called "Meteo+" then. In any other language it is in
  English (#16).
- Weather+ is on the phone in the place of the game's Weather app, with a PengVIn that can do that (this
  fork's). The game's app is back when the mod is off or stops, or with `phone_app = 0`. With any other
  PengVIn both are there (#16).
- Weather+ has the phone's own sounds: going from card to card sounds as going from app to app, opening a
  card as opening an app, and Back as in the game's Weather app. The names are from the game's data (#16).
- The temperatures of later hours and of tomorrow are those of that hour, as in the game's own forecast: in
  Weather+ and in what the game's Weather app is told. They were as warm as now before (#16).
- A mix has a temperature between those of its two weathers, as on the phone's home screen: in Weather+ and
  in what the game's Weather app is told (#16).
- Weather+: the other weather of a mix shows better in the icon (the sun behind clouds, haze, a storm in the
  rain), overcast has an icon of its own, and a sunny weather is called clear by night (#16).
- The weather planned stays when you change the settings or update the mod; they count for what is planned
  after it. Only what you turn off ends the plan early, and `force` only holds it up (#17).
- New: Weather+, the mod's own app on the phone (PengVIn 0.3.2 or newer). It has the weather now with
  the shares of a mix, the next hours, when it rains and how much, the next 24 hours, tomorrow, and a
  warning a day ahead of a hurricane. `phone_app = 0` leaves it out (#16).
- Everything takes twice as long: the changes (2.5 to 10 minutes, the slow ones up to 24), the weathers and
  the spells. Clouds have the time to come in, and the sky is settled as much of the time as before, with
  the same odds. `spell_minutes_min` and `spell_minutes_max` are 20 and 180 now. A settings file that
  still has 10 and 90 counts as those (#15).
- The log tells how the game itself spreads the clouds of a new weather, and its own weather schedule. It is
  only read (#15).
- The guide and the settings file say how clouds come in as the game does it. They don't form nearby and
  roll over you (#15).

## 1.0.0 (25 December 2026)

The first version of this fork, for PengVIn. It is the original mod's 0.2.3 with its pull request 7
(more realistic weather inside the spells, by Coalmeow), and the changes below. The numbers are this
repository's pull requests.

**The weather**

- All weather in free roam is the mod's. Fair spells are its own, settled and mostly sunny, instead of
  the game's weather for the chapter (#4).
- Light spells, with sun and clouds by turns, and sunny breaks in changeable spells (#1).
- Six more kinds of weather: high pressure, scattered clouds, mixed sky, heavy mixed sky, and showers
  under a clear or a mixed sky (#4).
- The spring, summer and autumn versions of the weathers, in any chapter (#9).
- Rare long spells of rain, grey skies or sun, for half an in-game day to two (#11).
- Mixes of two weathers whose shares wander (#12).

**The changes from one weather to the next**

- Each fade has a length of its own (#2), now 75 seconds to 5 minutes, and up to 12 for the slow ones
  (#12, #13).
- The whole sky fades. With the game's timed transition, part of it jumped at the end (#10).

**With the game**

- The weather is planned a day ahead and follows the game's clock (#8).
- The phone's Weather app forecasts the mod's weather (#5).
- The weather moves on while you sleep or skip time (#6).
- A schedule file tells the weather to come, and what the phone was told against what came (#7).
- No sudden storm or old rain after a mission (#1, #3), and a weather left held by something else is
  taken back (#3, #4).
- Free roam is told from a mission by the game's mission flag, and loading a save is no longer taken for
  a mission (#13).
- The game's two names for a weather count as one, so the mod no longer mistakes its own weather for a
  mission's (#13).

**The repository**

- A README of its own, with the details moved to `docs/`, and this changelog. The package has the
  screenshot, so PengVIn's Mods page shows it.

**Settings**

- New: `light_share`, `sunny_breaks`, `fades`, `long_spells`, `mixes`, `seasonal`, `phone_forecast`,
  `sleep` and `schedule`.
- `fair_share` is 25 by default (was 40), and is about the mod's own fair spells (#1, #4).
- `rain_fix` is off by default: under PengVIn it rains without it (#8).

## 0.2.3 and before

These are the original mod's versions, by Adstar123:
[VarIable Weather Everywhere](https://github.com/Adstar123/VarIable-Weather-Everywhere).
