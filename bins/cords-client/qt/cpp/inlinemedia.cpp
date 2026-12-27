#include "inlinemedia.h"
#include <QAudioOutput>
#include <QBuffer>
#include <QMediaPlayer>
#include <QPainter>
#include <QPointer>
#include <QVideoFrame>
#include <QVideoSink>

namespace {
// Mutated only on the Qt GUI thread. A single decoder bounds decoded
// video frames, independently of the payload budget across visible rows.
QPointer<InlineMedia> activePlayer;
qsizetype retained = 0;
constexpr qsizetype budget = 128 * 1024 * 1024;
}

class MoviePlayback {
public:
    QBuffer buffer;
    QVideoSink sink;
    QAudioOutput audio;
    QMediaPlayer player;
};

InlineMedia::InlineMedia(QQuickItem *parent) : QQuickPaintedItem(parent) {}
InlineMedia::~InlineMedia() {
    retained -= m_retained;
}
void InlineMedia::setProgress(int value) {
    if (m_progress == value) return;
    m_progress = value;
    emit progressChanged();
}
void InlineMedia::dropPlayback() {
    if (activePlayer == this) activePlayer.clear();
    m_playback.reset();
    m_frame = {};
    emit timelineChanged();
    update();
}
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
    if ((isVisible() || audioOnly()) && !m_failed && seekable())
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
    dropPlayback();
    retained -= m_retained;
    m_retained = 0;
    m_bytes = rust::Vec<uint8_t>();
    m_audio = false;
    setProgress(0);
    m_title.clear();
    m_failureReason.clear();
    m_loaded = m_failed = false;
    update();
    emit changed();
}
void InlineMedia::present(QImage image, rust::Vec<uint8_t> bytes, QString title, bool audio, QString failureReason) {
    if (m_loaded) reset();
    const auto size = image.sizeInBytes() + qsizetype(bytes.size());
    if (size <= budget - retained) {
        retained += size;
        m_retained = size;
        m_frame = std::move(image);
        m_bytes = std::move(bytes);
        m_audio = audio;
    }
    m_title = std::move(title);
    m_failureReason = std::move(failureReason);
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
    if (!movie() || m_failed || (!isVisible() && !audioOnly())) return;
    if (playing()) {
        m_playback->player.pause();
        return;
    }
    if (!m_playback) {
        if (auto *previous = activePlayer.data(); previous && previous != this) {
            previous->dropPlayback();
            emit previous->changed();
        }
        activePlayer = this;
        m_playback = std::make_unique<MoviePlayback>();
        auto *playback = m_playback.get();
        playback->buffer.setData(QByteArray::fromRawData(
            reinterpret_cast<const char *>(m_bytes.data()), qsizetype(m_bytes.size())));
        playback->buffer.open(QIODevice::ReadOnly);
        playback->audio.setMuted(true);
        auto &player = playback->player;
        if (!m_audio) player.setVideoSink(&playback->sink);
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
