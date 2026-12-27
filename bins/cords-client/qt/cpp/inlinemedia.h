#pragma once
#include <QQuickPaintedItem>
#include <QImage>
#include <QtQml/qqmlregistration.h>
#include <memory>
#include "rust/cxx.h"

class MoviePlayback;
class InlineMedia : public QQuickPaintedItem {
    Q_OBJECT
    QML_ELEMENT
    Q_PROPERTY(bool loaded READ loaded NOTIFY changed)
    Q_PROPERTY(bool hasFrame READ hasFrame NOTIFY changed)
    Q_PROPERTY(bool movie READ movie NOTIFY changed)
    Q_PROPERTY(bool audioOnly READ audioOnly NOTIFY changed)
    Q_PROPERTY(int progress READ progress NOTIFY progressChanged)
    Q_PROPERTY(bool playing READ playing NOTIFY changed)
    Q_PROPERTY(QString failureReason READ failureReason NOTIFY changed)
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
    bool movie() const { return !m_bytes.empty(); }
    bool audioOnly() const { return m_audio; }
    int progress() const { return m_progress; }
    void setProgress(int value);
    bool playing() const;
    bool muted() const;
    qint64 position() const;
    qint64 duration() const;
    bool seekable() const;
    Q_INVOKABLE void seek(qint64 milliseconds);
    bool failed() const { return m_failed; }
    QString failureReason() const { return m_failureReason; }
    QString title() const { return m_title; }
    qreal ratio() const { return m_frame.isNull() ? 16.0 / 9 : qreal(m_frame.width()) / m_frame.height(); }
    void present(QImage image, rust::Vec<uint8_t> bytes, QString title, bool audio = false, QString failureReason = {});
    void paint(QPainter *painter) override;
    Q_INVOKABLE void toggle();
    Q_INVOKABLE void toggleMute();
    Q_INVOKABLE void reset();
signals:
    void changed();
    void timelineChanged();
    void progressChanged();
private:
    QImage m_frame;
    // The decoder's buffer borrows this allocation. Destroy playback first.
    rust::Vec<uint8_t> m_bytes;
    qsizetype m_retained = 0;
    int m_progress = 0;
    bool m_audio = false;
    void dropPlayback();
    QString m_title, m_failureReason;
    bool m_loaded = false;
    bool m_failed = false;
    std::unique_ptr<MoviePlayback> m_playback;
};
