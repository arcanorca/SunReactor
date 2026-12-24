#!/bin/sh
# G2 T5: a stale config under a reused PID fails the city test.
# Usage: tests/g2/flaky_city.sh <lib test binary>. Leaves its temporary folders behind.
test_name=tui::decision_tests::a_city_without_a_match_says_so_and_coordinates_replace_the_city
for key in latitude longitude; do
    TMPDIR=$(mktemp -d) KEY=$key NAME=$test_name sh -c '
        mkdir "$TMPDIR/sunreactor-tui-test-$$-0"
        printf "[location]\n%s = 9.0\n" "$KEY" >"$TMPDIR/sunreactor-tui-test-$$-0/config.toml"
        exec "$0" --exact "$NAME"' "$1"
done
