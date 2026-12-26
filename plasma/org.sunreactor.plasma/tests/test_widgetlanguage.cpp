#include "i18nstub.h"

#include <KLocalizedString>
#include <QLibraryInfo>
#include <QQmlComponent>
#include <QQmlContext>
#include <QQmlEngine>
#include <QSaveFile>
#include <QTemporaryDir>
#include <QTest>
#include <locale.h>

class TestWidgetLanguage : public QObject
{
    Q_OBJECT

private Q_SLOTS:
    void storeInstallWithoutPlugin()
    {
        I18nStub system;
        system.mark = QStringLiteral(" (system)");
        QQmlEngine engine;
        // The Store archive ships QML only. Keep local plugin builds off the import path.
        engine.setImportPathList({QLibraryInfo::path(QLibraryInfo::QmlImportsPath), QStringLiteral("qrc:/qt/qml")});
        engine.rootContext()->setContextObject(&system);
        QQmlComponent component(&engine);
        component.setData(R"(
            import QtQml
            import "Translate.js" as Tr
            QtObject {
                readonly property string title: Tr.srI18nd("", "SunReactor setup needed")
                readonly property string action: Tr.srI18ndc("", "@action:inmenu", "Update Now")
                readonly property string hours: Tr.srI18ndp("", "%1 hour", "%1 hours", 2)
            }
        )", QUrl::fromLocalFile(QStringLiteral(PLASMA_UI_DIR "/Store.qml")));
        QScopedPointer<QObject> widget(component.create());
        QVERIFY2(widget, qPrintable(component.errorString()));
        QCOMPARE(widget->property("title").toString(), QStringLiteral("SunReactor setup needed (system)"));
        QCOMPARE(widget->property("action").toString(), QStringLiteral("Update Now (system)"));
        QCOMPARE(widget->property("hours").toString(), QStringLiteral("2 hours (system)"));
    }

    void liveSwitch()
    {
        QTemporaryDir config;
        QVERIFY(config.isValid());
        qputenv("XDG_CONFIG_HOME", config.path().toUtf8());
        KLocalizedString::addDomainLocaleDir("plasma_applet_org.sunreactor.plasma",
                                             QStringLiteral(LOCALE_DIR));
        const auto languages = KLocalizedString::languages();
        const auto originalLocale = uselocale(nullptr);
        I18nStub system;
        system.mark = QStringLiteral(" (system)");
        QQmlEngine engine;
        engine.addImportPath(QStringLiteral(QML_IMPORT_DIR));
        engine.rootContext()->setContextObject(&system);
        QQmlComponent component(&engine);
        component.setData(R"(
            import QtQml
            import org.sunreactor.plasma
            import "Translate.js" as Tr
            import "Format.js" as Format
            QtObject {
                readonly property int count: WidgetLanguage.choices.length
                readonly property string label: Tr.srI18nd("", "Language")
                function languageAt(index: int): string { return WidgetLanguage.choices[index].value }
                readonly property string title: Tr.srI18nd("", "General")
                readonly property string hours: Tr.srI18ndp("", "%1 hour", "%1 hours", 2)
                readonly property string percent: Format.percent(39)
                function save(code: string): bool { return WidgetLanguage.save(code) }
            }
        )", QUrl::fromLocalFile(QStringLiteral(PLASMA_UI_DIR "/Example.qml")));
        QScopedPointer<QObject> widget(component.create());
        QVERIFY2(widget, qPrintable(component.errorString()));
        QCOMPARE(widget->property("title").toString(), QStringLiteral("General (system)"));
        bool saved = false;
        const int count = widget->property("count").toInt();
        QVERIFY(count >= 68);
        for (int index = 0; index < count; ++index) {
            QString code;
            QVERIFY(QMetaObject::invokeMethod(widget.data(), "languageAt", Q_RETURN_ARG(QString, code),
                                              Q_ARG(int, index)));
            QVERIFY(QMetaObject::invokeMethod(widget.data(), "save", Q_RETURN_ARG(bool, saved),
                                              Q_ARG(QString, code)));
            QVERIFY2(saved, qPrintable(code));
            const auto label = widget->property("label").toString();
            QVERIFY2(!label.isEmpty(), qPrintable(code));
            if (!code.startsWith(QLatin1String("en_"))) {
                QVERIFY2(label != QLatin1String("Language"), qPrintable(code));
            }
        }
        QVERIFY(QMetaObject::invokeMethod(widget.data(), "save", Q_RETURN_ARG(bool, saved),
                                          Q_ARG(QString, QStringLiteral("tr"))));
        QVERIFY(saved);
        QCOMPARE(widget->property("title").toString(), QStringLiteral("Genel"));
        QCOMPARE(widget->property("hours").toString(), QStringLiteral("2 saat"));
        QCOMPARE(widget->property("percent").toString(), QStringLiteral("%39"));
        const auto path = config.filePath(QStringLiteral("sunreactor/language"));
        QFile file(path);
        QVERIFY(file.open(QIODevice::ReadOnly));
        QCOMPARE(file.readAll(), QByteArray("tr\n"));
        file.close();
        QSaveFile external(path);
        QVERIFY(external.open(QIODevice::WriteOnly));
        QCOMPARE(external.write("en_US\n"), 6);
        QVERIFY(external.commit());
        QTRY_COMPARE(widget->property("title").toString(), QStringLiteral("General"));
        QCOMPARE(widget->property("hours").toString(), QStringLiteral("2 hours"));
        QVERIFY(QFile::remove(path));
        QTRY_COMPARE(widget->property("title").toString(), QStringLiteral("General (system)"));
        QCOMPARE(KLocalizedString::languages(), languages);
        QVERIFY(uselocale(nullptr) == originalLocale);
    }
};

QTEST_GUILESS_MAIN(TestWidgetLanguage)
#include "test_widgetlanguage.moc"
