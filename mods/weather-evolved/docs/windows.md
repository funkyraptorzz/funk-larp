# Windows

The original mod is a DLL for **larp** and its forks, and the code for that is still in this
repository. But this version is made for PengVIn and played there: its Windows DLL hasn't been built
or tried. On Windows, use [the original
mod](https://github.com/Adstar123/VarIable-Weather-Everywhere).

If you want to try this version all the same, [build it](development.md#building) and go by the notes
below. They are the original's. What works only under PengVIn: the phone's forecast, Weather+ and
the weather that moves on while you sleep.

## Installing under larp

1. Copy `WeatherEvolved.dll` and `WeatherEvolved.ini` into larp's `mods` folder. That is the folder
   beside `bin`, `series-x.cmd` and `options.ini` (create it if it isn't there). larp loads every DLL
   in it at start.
2. Start the game as usual.

To uninstall, delete `WeatherEvolved.dll`, `WeatherEvolved.ini`, `WeatherEvolved.state` and the
`WeatherEvolved.schedule` files. Your saves keep whatever season they were last on. To start the
weather afresh, delete `WeatherEvolved.state` alone.

`WeatherEvolved.log`, written next to the DLL, says what the mod found and everything it changes.
Look there first if something seems off.

## Under VODKA (untested, should work)

VODKA is a fork of the same larp code, so the mod should work the same way. This is a best guess from
VODKA's source: it hasn't been tested under VODKA yet. What differs:

* **The mods folder is beside `vodka.exe`**, not beside a `bin` folder: put both files in `<your VODKA
  folder>\mods` (create it if it isn't there). VODKA's launcher can also point at another mods folder
  (`LARP_MODS_DIR`); then use that one.
* **Leave VODKA's "Weather Fix" toggle off** (it is off by default). It runs its own weather
  progression and season sync, and its watchdog lets go of any held weather after two minutes in free
  roam, which ends each of this mod's weathers early. The two would pull the weather in different
  directions.
* **VODKA's "Rain Fix" toggle can stay on or off.** It repairs the same dry rain presets as this mod's
  `rain_fix`, and the two take turns without fighting: each leaves alone a weather that already rains.
  VODKA's also sets the falling rain straight from the current weather, so with it on, rain can start
  falling before the clouds have arrived.

Everything else is the same: the game image is named the same way, the script commands are found the
same way, and the settings file and `WeatherEvolved.log` sit next to the DLL.

## Under larp-more-better

The mods folder is the usual one, beside `bin` and `options.ini`. **Turn off its built-in weather
fix**: it is the same one as VODKA's Weather Fix and lets go of held weather after two minutes.
`weather_fix = off` in `options.ini` (Weather correction in its Desktop Launcher) does it, but its
presets turn it back on, so the sure way is this line in `env.ini`, beside `options.ini` (create the
file if it isn't there):

```
LARP_WEATHER_FIX = 0
```

## Rain

Under larp most of the game's rain weathers bring the clouds but no rain, because the precipitation
presets they point at are dry. The original's author held each rain and storm type in turn there, and
only the tropical storm and the hurricane put real rain on the player. `rain_fix = 1` gives each dry
type the game's own rainy preset of its kind. It is off by default in this version, because under
PengVIn it rains without it, so turn it on under larp.
