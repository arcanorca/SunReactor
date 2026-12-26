#!/usr/bin/env bash
# The widget plugin with the test harness compiled in (the released one has
# none), built on the oldest supported Qt. Run by run.sh inside Debian 13.
set -euo pipefail

apt-get update -qq
DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
    cmake extra-cmake-modules g++ make qt6-base-dev qt6-declarative-dev libkf6i18n-dev >/dev/null
cmake -S /src/plasma/org.sunreactor.plasma -B /tmp/build -DCMAKE_BUILD_TYPE=Release -DBUILD_TESTING=ON \
    -DCMAKE_INSTALL_PREFIX=/usr -DKDE_INSTALL_QMLDIR=qml >/dev/null
cmake --build /tmp/build -j4 --target sunreactorplugin sunreactorpluginplugin >/dev/null
rm -rf /out/harness-qml
DESTDIR=/tmp/stage cmake --install /tmp/build >/dev/null
cp -R /tmp/stage/usr/qml /out/harness-qml
