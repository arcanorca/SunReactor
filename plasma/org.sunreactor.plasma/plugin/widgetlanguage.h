#pragma once

#include <QFileSystemWatcher>
#include <QQmlEngine>
#include <QVariantList>

class WidgetLanguage : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON
    Q_PROPERTY(QString code READ code NOTIFY codeChanged)
    Q_PROPERTY(QVariantList choices READ choices CONSTANT)

public:
    explicit WidgetLanguage(QObject *parent = nullptr);
    QString code() const { return m_code; }
    QVariantList choices() const { return m_choices; }
    Q_INVOKABLE bool save(const QString &code);
    Q_INVOKABLE QString translate(const QString &context, const QString &text,
                                  const QString &plural, const QVariantList &args) const;

Q_SIGNALS:
    void codeChanged();

private:
    void reload();
    bool supported(const QString &code) const;
    QFileSystemWatcher m_watcher;
    QString m_directory;
    QString m_code;
    QVariantList m_choices;
};
