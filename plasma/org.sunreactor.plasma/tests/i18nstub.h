#pragma once

// The i18n functions Plasma provides to a plasmoid, for QML tests that load
// package files without it.
#include <QObject>
#include <QString>
#include <QVariant>

class I18nStub : public QObject
{
    Q_OBJECT
public:
    using QObject::QObject;
    /*! Appended to every translation, so a test can follow translated text. */
    QString mark;
    Q_INVOKABLE QString i18nd(const QString &, const QString &text,
                              const QVariant &a1 = {}, const QVariant &a2 = {},
                              const QVariant &a3 = {}) const
    {
        return formatArgs(text, a1, a2, a3) + mark;
    }
    Q_INVOKABLE QString i18ndc(const QString &, const QString &, const QString &text,
                               const QVariant &a1 = {}, const QVariant &a2 = {},
                               const QVariant &a3 = {}) const
    {
        return formatArgs(text, a1, a2, a3) + mark;
    }
    Q_INVOKABLE QString i18ndp(const QString &, const QString &singular, const QString &plural,
                               int n, const QVariant &a1 = {}, const QVariant &a2 = {}) const
    {
        return formatArgs(n == 1 ? singular : plural, n, a1, a2) + mark;
    }

private:
    static QString formatArgs(const QString &text, const QVariant &a1,
                              const QVariant &a2, const QVariant &a3)
    {
        QString out = text;
        if (a1.isValid()) {
            out.replace(QStringLiteral("%1"), a1.toString());
        }
        if (a2.isValid()) {
            out.replace(QStringLiteral("%2"), a2.toString());
        }
        if (a3.isValid()) {
            out.replace(QStringLiteral("%3"), a3.toString());
        }
        return out;
    }
};
