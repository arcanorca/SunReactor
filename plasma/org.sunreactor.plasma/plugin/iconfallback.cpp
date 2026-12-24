/*
 * An icon theme without the Breeze names would leave icon-only controls (the
 * theme picker, the pause durations arrow) empty. Qt looks in the fallback
 * search paths for a name the theme lacks: these are added to them, after
 * whatever is there.
 */

#include <QCoreApplication>
#include <QIcon>

namespace {
void addFallbackIcons()
{
    const QString path = QStringLiteral(":/org/sunreactor/plasma/icons");
    QStringList paths = QIcon::fallbackSearchPaths();
    if (!paths.contains(path)) {
        QIcon::setFallbackSearchPaths(paths << path);
    }
}
}

Q_COREAPP_STARTUP_FUNCTION(addFallbackIcons)
