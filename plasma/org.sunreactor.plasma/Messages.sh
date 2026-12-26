#!/bin/sh
# Regenerates po/<domain>.pot and merges it into every po/<lang>/<domain>.po.
# With a file name, only writes the template there (the translation check).
set -e
cd "$(dirname "$0")"
domain=plasma_applet_org.sunreactor.plasma
template=${1:-po/$domain.pot}
# The i18nd* calls name the domain first; tr() is the local wrapper around i18nd().
find package/contents -name '*.qml' -o -name '*.js' | LC_ALL=C sort |
    xgettext --files-from=- --from-code=UTF-8 --language=JavaScript \
        --kde --add-comments=i18n --sort-by-file --no-wrap \
        --package-name="$domain" --msgid-bugs-address=https://github.com/arcanorca/SunReactor/issues \
        -ki18nd:2 -ki18ndc:2c,3 -ki18ndp:2,3 -ki18ndcp:2c,3,4 -ktr:1 -ksrI18nd:2 -ksrI18ndc:2c,3 -ksrI18ndp:2,3 \
        -o "$template"
# The texts go through KI18n, not JavaScript's printf: without this msgfmt
# rejects the space of "39 %" as a bad format string.
sed -i '/^#[,.].*javascript-format/s/javascript-format/kde-format/' "$template"
[ -z "${1:-}" ] || exit 0
for po in po/*/"$domain".po; do
    [ -f "$po" ] && msgmerge --quiet --update --backup=none --no-wrap "$po" "po/$domain.pot"
done
