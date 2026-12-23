# Contributing to SunReactor

First off, thank you for your interest and for taking the time to check out the project!

I'll be honest upfront: my software engineering knowledge is pretty minimal. When building this daemon, my main focus was on stability and keeping things simple. I am very open to any feedback, fixes, and architectural suggestions.

## How You Can Contribute

*   **Bug Reports:** If something breaks (especially regarding `ddcutil` or specific multi-monitor quirks), please open an issue. It helps a ton if you include your system details (distro, DE, monitor models).
*   **Feature Requests:** Open an issue and let's discuss it. The core philosophy of this daemon is to remain lightweight and stable, so I might not merge every single feature, but it never hurts to talk about it.
*   **Pull Requests:** 
    *   Please open an issue to discuss your proposed changes before submitting a PR. This just makes sure we aren't duplicating work.
    *   If possible, run `cargo fmt` and `cargo clippy` before pushing your code.
    *   Any PRs that change core architectural decisions (like trying to introduce an async runtime or changing the offline-first logic) require a solid discussion first.

## Setting up the Dev Environment

Cloning and building the project locally is straightforward:

```bash
git clone https://github.com/arcanorca/SunReactor.git
cd SunReactor
cargo build
```

For the Plasma widget, install Qt 6, KDE Frameworks 6, Plasma development
packages, `cmake`, and `jq`, then run:

```bash
cmake -S plasma/org.sunreactor.plasma -B build/plasma -DBUILD_TESTING=ON
cmake --build build/plasma
QT_QPA_PLATFORM=offscreen ctest --test-dir build/plasma --output-on-failure
bash scripts/qmllint.sh
```

The lint script checks the built QML plugin and system Plasma imports, prints
the diagnostic count, and fails if it exceeds `scripts/qmllint.baseline`.
The baseline currently includes KDE's context-provided translation functions.

## Translations

The widget's texts are in `plasma/org.sunreactor.plasma/po/<language>/*.po`.
They started as machine-made first versions and await native readers. To
correct one, edit the `msgstr` lines in that file (keep `%1`-style
placeholders) and open a pull request. `tools/check_translations.py` (also part
of `ctest`) checks the files. After adding or changing a message in QML, run
`sh plasma/org.sunreactor.plasma/Messages.sh` and translate it in every
language.

In Arabic, Persian and Hebrew, put every number with its unit, and every range,
between U+2066 and U+2069 (with a U+200E before the dash of a range), or bidi
reordering tears it apart. The check names the ones that are not.

In Japanese, Chinese, Korean or Vietnamese also run
`tools/build_pixel_fonts.py` (needs fontTools and, the first time, the network):
the pixel skins' fonts hold only the characters the translations use. The
translation check fails when one is missing.
