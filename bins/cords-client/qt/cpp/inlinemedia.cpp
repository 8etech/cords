#include "inlinemedia.h"
#include <QAudioOutput>
#include <QBuffer>
#include <QMediaPlayer>
#include <QPainter>
#include <QVideoFrame>
#include <QVideoSink>

class MoviePlayback {
public:
    QBuffer buffer;
    QVideoSink sink;
    QAudioOutput audio;
    QMediaPlayer player;
};

InlineMedia::InlineMedia(QQuickItem *parent) : QQuickPaintedItem(parent) {}
InlineMedia::~InlineMedia() = default;
bool InlineMedia::playing() const {
    return m_playback && m_playback->player.playbackState() == QMediaPlayer::PlayingState;
}
bool InlineMedia::muted() const { return !m_playback || m_playback->audio.isMuted(); }
qint64 InlineMedia::position() const { return m_playback ? m_playback->player.position() : 0; }
qint64 InlineMedia::duration() const { return m_playback ? m_playback->player.duration() : 0; }
bool InlineMedia::seekable() const {
    return m_playback && m_playback->player.isSeekable() && duration() > 0;
}
void InlineMedia::seek(qint64 milliseconds) {
    if (isVisible() && !m_failed && seekable())
        m_playback->player.setPosition(qBound(qint64(0), milliseconds, duration()));
}
void InlineMedia::paint(QPainter *painter) {
    if (m_frame.isNull()) return;
    const auto size = QSizeF(m_frame.size()).scaled(boundingRect().size(), Qt::KeepAspectRatio);
    QRectF target(QPointF(), size);
    target.moveCenter(boundingRect().center());
    painter->setRenderHint(QPainter::SmoothPixmapTransform);
    painter->drawImage(target, m_frame);
}
void InlineMedia::reset() {
    m_playback.reset();
    emit timelineChanged();
    m_frame = {};
    m_bytes.clear();
    m_title.clear();
    m_loaded = m_failed = false;
    update();
    emit changed();
}
void InlineMedia::present(QImage image, QByteArray bytes, QString title) {
    m_frame = std::move(image);
    m_bytes = std::move(bytes);
    m_title = std::move(title);
    m_loaded = true;
    m_failed = m_title.isEmpty() && m_frame.isNull() && !movie();
    update();
    emit changed();
}
void InlineMedia::toggleMute() {
    if (m_playback) m_playback->audio.setMuted(!muted());
    emit changed();
}
void InlineMedia::toggle() {
    if (!movie() || m_failed || !isVisible()) return;
    if (playing()) {
        m_playback->player.pause();
        return;
    }
    if (!m_playback) {
        m_playback = std::make_unique<MoviePlayback>();
        auto *playback = m_playback.get();
        playback->buffer.setData(m_bytes);
        playback->buffer.open(QIODevice::ReadOnly);
        playback->audio.setMuted(true);
        auto &player = playback->player;
        player.setVideoSink(&playback->sink);
        player.setAudioOutput(&playback->audio);
        connect(&player, &QMediaPlayer::positionChanged, this, &InlineMedia::timelineChanged);
        connect(&player, &QMediaPlayer::durationChanged, this, &InlineMedia::timelineChanged);
        connect(&player, &QMediaPlayer::seekableChanged, this, &InlineMedia::timelineChanged);
        connect(&player, &QMediaPlayer::playbackStateChanged, this, &InlineMedia::changed);
        connect(&player, &QMediaPlayer::errorOccurred, this, [this] {
            m_failed = true;
            emit changed();
        });
        connect(&playback->sink, &QVideoSink::videoFrameChanged, this, [this, playback](const QVideoFrame &frame) {
            if (m_playback.get() != playback || !frame.isValid()) return;
            if (frame.width() > 4096 || frame.height() > 4096 ||
                qint64(frame.width()) * frame.height() > 8294400) {
                m_failed = true;
                playback->player.stop();
                emit changed();
                return;
            }
            const bool first = m_frame.isNull();
            const auto oldRatio = ratio();
            m_frame = frame.toImage();
            if (first || !qFuzzyCompare(oldRatio, ratio())) emit changed();
            update();
        });
        // Never open a path, remote URL, playlist or unverified stream.
        player.setSourceDevice(&playback->buffer);
    }
    m_playback->player.play();
}
