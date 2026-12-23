# ddcutil fixtures

The MSI/BOE fixtures are redacted reconstructions of the block ordering reported
for the owner's Ubuntu 22.04 machine. They exercise the confirmed parser failure,
but they are not represented as the owner's byte-for-byte capture.

Before declaring the real MSI regression evidence complete, replace or supplement
these fixtures with the owner's exact redacted `ddcutil detect` output and record
its capture date, ddcutil version, selected bus, and expected selector here.

`v3_0_2_*.txt` are unmodified outputs of ddcutil 3.0.2 in an openSUSE
Tumbleweed container without access to `/dev/i2c-*` (`--noconfig --terse
detect`, exit 0; a denied `getvcp`, exit 1; no device nodes, exit 1).

`real_3_0_2_*.txt` were captured on 2026-12-23 with ddcutil 3.0.2 on an
amdgpu desktop with two DisplayPort monitors: `ddcutil --noconfig --terse
detect` (serial replaced) and `ddcutil --noconfig --bus N capabilities`. The
same run's `getvcp 10` answered `VCP 10 C 56 100`.

`source_*.txt` are **not** captures. They are written from the print
statements of the named ddcutil release (`ddc_report_display_by_dref` in
`src/ddc/ddc_display_ref_reports.c`; `i2c_report_active_display` / `_bus` in
`src/i2c/i2c_bus_core.c`): terse level, three spaces per indent depth, and the
headers `Display N`, `Invalid display`, `Phantom display`, `Busy display` and
`DDC_disabled`. ddcutil 1.4 prints no `drm_connector_id` line.
