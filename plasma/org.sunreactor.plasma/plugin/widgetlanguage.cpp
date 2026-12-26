#include "widgetlanguage.h"

#include <KLocalizedString>
#include <QDir>
#include <QScopeGuard>
#include <QSaveFile>
#include <QStandardPaths>
#include <locale.h>
#include <memory>

WidgetLanguage::WidgetLanguage(QObject *parent)
    : QObject(parent)
    , m_directory(QStandardPaths::writableLocation(QStandardPaths::GenericConfigLocation)
                  + QStringLiteral("/sunreactor"))
{
    QFile languages(QStringLiteral(":/org/sunreactor/plasma/languages.tsv"));
    if (languages.open(QIODevice::ReadOnly)) {
        while (!languages.atEnd()) {
            const auto row = QString::fromUtf8(languages.readLine()).trimmed().split(QLatin1Char('\t'));
            if (row.size() == 2) {
                m_choices.append(QVariantMap{{QStringLiteral("value"), row.first()},
                                             {QStringLiteral("label"), row.last()}});
            }
        }
    }
    connect(&m_watcher, &QFileSystemWatcher::directoryChanged, this, &WidgetLanguage::reload);
    connect(&m_watcher, &QFileSystemWatcher::fileChanged, this, &WidgetLanguage::reload);
    reload();
}

bool WidgetLanguage::supported(const QString &code) const
{
    for (const auto &entry : m_choices) {
        if (entry.toMap().value(QStringLiteral("value")).toString() == code) {
            return true;
        }
    }
    return code == QLatin1String("system");
}

void WidgetLanguage::reload()
{
    // Atomic replacement drops the inode watch. Watch the directory as well,
    // including the first write by the TUI.
    QDir().mkpath(m_directory);
    if (!m_watcher.directories().contains(m_directory)) {
        m_watcher.addPath(m_directory);
    }
    QFile file(m_directory + QStringLiteral("/language"));
    QString code;
    if (file.open(QIODevice::ReadOnly)) {
        if (!m_watcher.files().contains(file.fileName())) {
            m_watcher.addPath(file.fileName());
        }
        code = QString::fromUtf8(file.read(128)).trimmed();
    }
    if (!supported(code)) {
        code = QStringLiteral("system");
    }
    if (m_code != code) {
        m_code = code;
        Q_EMIT codeChanged();
    }
}

bool WidgetLanguage::save(const QString &code)
{
    QSaveFile file(m_directory + QStringLiteral("/language"));
    const auto bytes = code.toUtf8() + '\n';
    if (!supported(code) || !file.open(QIODevice::WriteOnly)
        || file.write(bytes) != bytes.size() || !file.commit()) {
        return false;
    }
    reload();
    return true;
}

QString WidgetLanguage::translate(const QString &context, const QString &text,
                                  const QString &plural, const QVariantList &args) const
{
    constexpr auto domain = "plasma_applet_org.sunreactor.plasma";
    auto message = !plural.isEmpty() ? ki18ndp(domain, text.toUtf8().constData(), plural.toUtf8().constData())
        : !context.isEmpty() ? ki18ndc(domain, context.toUtf8().constData(), text.toUtf8().constData())
                             : ki18nd(domain, text.toUtf8().constData());
    // Leave Plasma's language list and the shared QML engine untouched.
    if (m_code != QLatin1String("system")) {
        message = message.withLanguages({m_code});
    }
    for (qsizetype i = 0; i < args.size(); ++i) {
        message = i == 0 && !plural.isEmpty() ? message.subs(args[i].toInt())
                                              : message.subs(args[i].toString());
    }
    // GNU gettext suppresses all catalogs under C and C.UTF-8. When the
    // user explicitly selected a translation, enable catalog lookup for
    // this call only. Never change Plasma's process locale.
    static const std::unique_ptr<std::remove_pointer_t<locale_t>, decltype(&freelocale)> messages(
        newlocale(LC_MESSAGES_MASK, "en_US.UTF-8", nullptr), freelocale);
    const auto previous = messages && m_code != QLatin1String("system")
        ? uselocale(messages.get()) : nullptr;
    const auto restore = qScopeGuard([previous] {
        if (previous) {
            uselocale(previous);
        }
    });
    return message.toString();
}
