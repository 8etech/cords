#pragma once
#include <QQuickPaintedItem>
#include <QImage>
#include <QtQml/qqmlregistration.h>
#include <memory>

class MoviePlayback;
class InlineMedia : public QQuickPaintedItem {
    Q_OBJECT
    QML_ELEMENT
    Q_PROPERTY(bool loaded READ loaded NOTIFY changed)
    Q_PROPERTY(bool hasFrame READ hasFrame NOTIFY changed)
    Q_PROPERTY(bool movie READ movie NOTIFY changed)
    Q_PROPERTY(bool playing READ playing NOTIFY changed)
    Q_PROPERTY(QString title READ title NOTIFY changed)
    Q_PROPERTY(bool failed READ failed NOTIFY changed)
    Q_PROPERTY(qint64 position READ position NOTIFY timelineChanged)
    Q_PROPERTY(qint64 duration READ duration NOTIFY timelineChanged)
    Q_PROPERTY(bool seekable READ seekable NOTIFY timelineChanged)
    Q_PROPERTY(bool muted READ muted NOTIFY changed)
    Q_PROPERTY(qreal ratio READ ratio NOTIFY changed)
public:
    explicit InlineMedia(QQuickItem *parent = nullptr);
    ~InlineMedia() override;
    bool hasFrame() const { return !m_frame.isNull(); }
    bool loaded() const { return m_loaded; }
    bool movie() const { return !m_bytes.isEmpty(); }
    bool playing() const;
    bool muted() const;
    qint64 position() const;
    qint64 duration() const;
    bool seekable() const;
    Q_INVOKABLE void seek(qint64 milliseconds);
    bool failed() const { return m_failed; }
    QString title() const { return m_title; }
    qreal ratio() const { return m_frame.isNull() ? 16.0 / 9 : qreal(m_frame.width()) / m_frame.height(); }
    void present(QImage image, QByteArray bytes, QString title);
    void paint(QPainter *painter) override;
    Q_INVOKABLE void toggle();
    Q_INVOKABLE void toggleMute();
    Q_INVOKABLE void reset();
signals:
    void changed();
    void timelineChanged();
private:
    QImage m_frame;
    QByteArray m_bytes;
    QString m_title;
    bool m_loaded = false;
    bool m_failed = false;
    std::unique_ptr<MoviePlayback> m_playback;
};
