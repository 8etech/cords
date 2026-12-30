#pragma once
#include <QQuickPaintedItem>
#include <QAudioDevice>
#include <QAudioOutput>
#include <QMediaDevices>
#include <QPointer>
#include <QImage>
#include <QtQml/qqmlregistration.h>
#include <memory>
#include "rust/cxx.h"

// Process-local output routing. The controller resets it at the vault
// boundary. No device identifiers enter the presentation model.
class SpeakerSession : public QObject {
    Q_OBJECT
    QML_ANONYMOUS
    Q_PROPERTY(QStringList choices READ choices NOTIFY devicesChanged)
    Q_PROPERTY(int index READ index NOTIFY devicesChanged)
    Q_PROPERTY(int volume READ volume NOTIFY volumeChanged)
    Q_PROPERTY(bool silenced READ silenced NOTIFY silencedChanged)
    Q_PROPERTY(bool available READ available NOTIFY devicesChanged)
public:
    Q_INVOKABLE void refresh();
    Q_INVOKABLE void select(int index);
    Q_INVOKABLE void setVolume(int value);
    Q_INVOKABLE void silence(bool enabled);
    bool silenced() const { return m_silenced; }
    void reset();
    void attach(QAudioOutput *output);
    QStringList choices() const;
    int index() const;
    bool available() const { return !selectedDevice().isNull(); }
    int volume() const { return m_volume; }
signals:
    void devicesChanged();
    void volumeChanged();
    void silencedChanged();
private:
    QAudioDevice selectedDevice() const;
    void updateDevice();
    QPointer<QAudioOutput> m_output;
    std::unique_ptr<QMediaDevices> m_devices;
    QList<QAudioDevice> m_choices;
    QAudioDevice m_default;
    QByteArray m_selected;
    int m_volume = 100;
    bool m_silenced = false;
};

// A selection is not permission to capture. Only a native audio producer
// can start a stream, and stale buffers from a previous selection are refused.
class InputSession : public QObject {
    Q_OBJECT
    QML_ANONYMOUS
    Q_PROPERTY(QStringList choices READ choices NOTIFY changed)
    Q_PROPERTY(int index READ index NOTIFY changed)
    Q_PROPERTY(int gain READ gain NOTIFY changed)
public:
    Q_INVOKABLE void discover();
    Q_INVOKABLE void select(int index);
    Q_INVOKABLE void setGain(int value);
    QStringList choices() const;
    int index() const;
    int gain() const { return m_gain; }
    void reset();
    quint64 begin(const QByteArray &device);
    void stop();
    bool process(quint64 stream, QList<qint16> &mono) const;
signals:
    void changed();
private:
    friend class ControllerTest;
    void replace(const QList<QPair<QByteArray, QString>> &devices);
    std::unique_ptr<QMediaDevices> m_devices;
    QList<QPair<QByteArray, QString>> m_inputs;
    QByteArray m_selected;
    quint64 m_generation = 0;
    bool m_active = false;
    int m_gain = 100;
};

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
    void setSpeakers(SpeakerSession *session) { m_speakers = session; }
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
    QPointer<SpeakerSession> m_speakers;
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
