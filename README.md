<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.svg">
    <img src="assets/logo.svg" alt="OpenAudi Scan" width="440">
  </picture>
</p>

<p align="center">
  <strong>Open-source diagnostics for Audi vehicles.</strong><br>
  Works with inexpensive ELM327 and STN adapters (OBDLink, vLinker, …) over USB or Bluetooth,<br>
  and comes with simulated cars, so you can try every screen without a vehicle.
</p>

<p align="center">
  <a href="https://github.com/benkne/openaudi-scan/releases/latest"><img src="https://img.shields.io/github/v/release/benkne/openaudi-scan?color=2ee6c5&label=release" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-1a212b" alt="Platform: Windows, macOS, Linux">
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20egui-b84f30" alt="Built with Rust and egui">
  <a href="#license"><img src="https://img.shields.io/badge/code-MIT%20%2F%20Apache--2.0-6b665e" alt="Code license: MIT or Apache-2.0"></a>
  <a href="assets/obdb/README.md"><img src="https://img.shields.io/badge/signal%20data-CC%20BY--SA%204.0-6b665e" alt="Signal data license: CC BY-SA 4.0"></a>
</p>

<p align="center">
  <a href="https://github.com/benkne/openaudi-scan/releases/latest"><strong>Download</strong></a>
  &nbsp;·&nbsp; <a href="#usage">Usage</a>
  &nbsp;·&nbsp; <a href="#values-by-number">Values</a>
  &nbsp;·&nbsp; <a href="#how-it-works">How it works</a>
</p>

![Values of the engine control unit](docs/screenshots/found.png)

> **Status: early (0.1), not yet tested on a real car.** So far it has only been checked against
> the simulated cars and recorded answers of real ones. The first target is the European A4 from
> 2016 (B9). Reports from real cars are very welcome, see [Contributing](#contributing).

## Features

- **Control units:** finds the control units of the car, shows them on a plan of the car, and
  reads their part and software numbers.
- **Faults:** reads the fault memory of every control unit, with the status in words. Clearing
  asks you to confirm first.
- **Values:** finds the values a newer control unit (UDS) offers, names them and shows them live.
  About 2,100 numbers are known from other Audis. Older units (KWP2000) show measuring groups 1 to 255.
- **Live data:** standard engine values with charts and recording as a CSV table. Metric or imperial units.
- **Coding:** shows and changes the long coding of newer control units. This is locked at first,
  and the old coding is saved before every change.
- **Explanations:** name values, coding switches and faults yourself, or load such names from files.
- **Checks:** battery and alternator test, and the state of the exhaust self-tests.
- **Report and console:** a report to print or send, and raw commands with a log.
- **Electric cars:** reaches units that use the longer 29-bit addresses.

Not possible or not implemented yet:

- Adaptation, output tests, basic settings and service resets. They write to the car, and there
  is no checked open data for them.
- Names for coding bits, most manufacturer fault numbers and the measuring groups of older cars.
  There is no free source for these texts, but you can [add them](#explanations).
- Control units on the older K-line, for which these adapters are too slow.
- Anything that needs the maker's online access (component protection, keys).

Apart from clearing faults, the coding you unlock yourself and commands you type into the
console, the program writes nothing to the car.

| | |
|---|---|
| ![Faults of a control unit](docs/screenshots/unit.png) | ![Live data](docs/screenshots/live.png) |
| ![Values with charts](docs/screenshots/values.png) | ![Coding](docs/screenshots/coding.png) |

## Usage

1. Download the program for your system from the [latest release](https://github.com/benkne/openaudi-scan/releases/latest) and unpack it.
   It is not signed, so Windows or macOS may ask before starting it for the first time.
2. Plug the adapter into the car's diagnostic socket and switch the ignition on. Many cheap
   adapters are powered by the car, so they answer only when plugged in.
3. Pick the adapter's port and connect.

An adapter with an HS/MS switch, made for other brands, must be set to **HS**.
No car nearby? Choose one of the simulated cars.

Command-line options:

| Option | What it does |
|---|---|
| `--demo <page>` | Opens a simulated car on `car`, `unit`, `values`, `found`, `coding`, `faults`, `live`, `checks`, `report`, `console`, `name` or `settings` |
| `--car a4`, `a4-2007`, `a3` or `e-tron` | Which simulated car; `a4` is the 2016 one |
| `--theme <light\|dark>` | Start in light or dark mode (default: the system setting) |
| `--screenshot <file.png>` | Saves a picture of the window and exits (used for the pictures above) |

## Values by number

Open a control unit, then **Values** and **Find values**. The program tries the numbers that
answered in cars of the same generation or on the same platform, and lists what your car has.
Tick up to eight to watch them live or record them.

- Coverage is best for the engine and gearbox. For a 2016 A4 (B9), about 700 engine and 160
  gearbox numbers are tried. Brakes, climate, gateway and instruments have a few each.
- **Unconfirmed** marks a meaning that is a guess for your model. A value in amber lies outside
  its expected range, so the number probably means something else in your car.
- Reading changes nothing in the car. Some values need the unit's extended diagnostic session,
  which is opened for them and closed again afterwards.
- **Save list** writes everything found, with the raw bytes and without the VIN.

## Explanations

The pen next to a value, switch or fault saves what it means for that part number.
Everything is kept as plain text in `Documents/OpenAudi Scan/explanations`:

- `my-explanations.tsv` holds your own notes: part number, what, text, separated by tabs.
  `what` is `fault 00283`, `group 001`, `value 001.2`, `data 1234`, `byte 05` or `bit 05.3`.
  A part number without its version letters (nine characters) covers all versions; `*` covers all parts.
- Other `.tsv` files in the same form, for example from other owners
- Readable label files (`.lbl`), named after the part number: measuring groups and long coding.
  To use one with another name, open the control unit and drop the file onto the window.
- Fault texts from diagnostic data files in the ODX format (`.odx`, ISO 22901-1): open the
  control unit and drop the file onto the window. Independent workshops can get such files from
  the maker. This is written after the standard and not yet tested with a genuine file.

Encrypted label files and databases cannot be loaded. Only share texts you may pass on.

## Building

Requires Rust 1.87 or newer ([rustup.rs](https://rustup.rs)).

```sh
cargo run --release
```

On Linux you also need the usual windowing and OpenGL development packages, e.g. on
Debian / Ubuntu:

```sh
sudo apt install libxkbcommon-dev libgl1-mesa-dev
```

Your user needs access to the serial device, for example by joining the `dialout` group.

## How it works

[PROTOCOL.md](PROTOCOL.md) describes the adapter commands, addresses, formulas and fault codes
the program uses, and which values come from a standard and which are estimated.

| File | Contents |
|---|---|
| `src/elm.rs`, `src/tp20.rs` | Adapter link, and the transport protocol of older Audis |
| `src/audi.rs`, `src/obd.rs` | Control units, measuring formulas, standard engine values, fault codes |
| `src/signals.rs` | Values by number, and how well they fit the car |
| `src/labels.rs` | Your own explanations and imported files |
| `src/worker.rs` | Background thread: connect, scan, read, clear, code, live values |
| `src/sim.rs` | Simulated adapter and cars |
| `src/app.rs`, `src/app/`, `src/widgets.rs` | egui user interface |
| `tools/import_obdb.py` | Updates the signal data from OBDb |

## Contributing

Issues and pull requests are welcome. What helps most is a list from a real car (**Save list** on
the Values page) together with model, year and engine. That list leaves out the VIN. It can
contain serial numbers, and the console log can contain the VIN, so please look through files before posting them.
Corrections to signal data are best sent to [OBDb](https://github.com/OBDb).

Before you open a pull request:

```sh
cargo fmt
cargo clippy -- -D warnings
cargo test
```

Please do not send texts or databases copied from commercial diagnostic programs.

## Disclaimer

Use at your own risk and never while driving. Clearing faults does not fix the cause and resets
the exhaust self-tests. Change coding only if you know what each bit means for exactly your part number.

This is an independent project. It is not affiliated with, endorsed by or connected to Audi AG.
"Audi" is a trademark of Audi AG and is used here only to describe which vehicles the program works with.

## License

The program's code is licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option. Unless you explicitly state otherwise, any contribution you intentionally submit
for inclusion in this work, as defined in the Apache-2.0 license, is dual licensed as above,
with no additional terms or conditions.

Data, fonts and libraries keep their own licenses:

- Vehicle signal definitions adapted from the [OBDb](https://github.com/OBDb), by OBDb
  contributors, licensed under [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/).
  Changed versions of this data must stay under that license; see [assets/obdb](assets/obdb/README.md).
- Fault code descriptions come from [OBDex](https://github.com/foerbsnavi/OBDex) (CC0-1.0).
- The bundled fonts, [Barlow](https://github.com/jpt/barlow) and
  [B612 Mono](https://github.com/polarsys/b612), are licensed under the SIL Open Font License 1.1
  (see [assets/fonts](assets/fonts)).
- Libraries, and the fonts that egui brings along: [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).
