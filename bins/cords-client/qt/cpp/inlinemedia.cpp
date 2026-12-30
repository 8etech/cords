#include "inlinemedia.h"
#include <QAudioOutput>
#include <QBuffer>
#include <algorithm>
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

void SpeakerSession::refresh() {
    if (!m_devices) {
        m_devices = std::make_unique<QMediaDevices>();
        connect(m_devices.get(), &QMediaDevices::audioOutputsChanged, this, &SpeakerSession::refresh);
    }
    m_choices = QMediaDevices::audioOutputs();
    m_default = QMediaDevices::defaultAudioOutput();
    updateDevice();
}
int SpeakerSession::index() const {
    if (m_selected.isEmpty()) return 0;
    for (int i = 0; i < m_choices.size(); ++i)
        if (m_choices[i].id() == m_selected) return i + 1;
    return -1;
}
QStringList SpeakerSession::choices() const {
    QStringList names{tr("System default")};
    for (int i = 0; i < m_choices.size(); ++i)
        names.append(QString::number(i + 1) + ". " + m_choices[i].description());
    return names;
}
QAudioDevice SpeakerSession::selectedDevice() const {
    const int i = index();
    return i == 0 ? m_default : m_choices.value(i - 1);
}
void SpeakerSession::select(int i) {
    if (i < 0 || i > m_choices.size()) return;
    m_selected = i == 0 ? QByteArray{} : m_choices.at(i - 1).id();
    updateDevice();
}
void SpeakerSession::updateDevice() {
    if (m_output) {
        const auto next = selectedDevice();
        if (next.isNull() || next.id() != m_output->device().id()) {
            m_output->setMuted(true);
            if (!next.isNull()) m_output->setDevice(next);
        }
    }
    emit devicesChanged();
}
void SpeakerSession::setVolume(int value) {
    value = qBound(0, value, 100);
    if (value == m_volume) return;
    m_volume = value;
    if (m_output) m_output->setVolume(value / 100.0f);
    emit volumeChanged();
}
void SpeakerSession::silence(bool enabled) {
    if (enabled && m_output) m_output->setMuted(true);
    if (enabled == m_silenced) return;
    // Releasing the session mute never resumes audible media on its own.
    m_silenced = enabled;
    emit silencedChanged();
}
void SpeakerSession::attach(QAudioOutput *output) {
    if (m_output) m_output->setMuted(true);
    output->setMuted(true);
    m_output = output;
    output->setVolume(m_volume / 100.0f);
    refresh();
}
void SpeakerSession::reset() {
    if (m_output) m_output->setMuted(true);
    m_output.clear();
    m_devices.reset();
    m_default = {};
    m_choices.clear();
    m_selected.clear();
    silence(false);
    setVolume(100);
    emit devicesChanged();
}

void InputSession::discover() {
    if (!m_devices) {
        m_devices = std::make_unique<QMediaDevices>();
        connect(m_devices.get(), &QMediaDevices::audioInputsChanged, this, &InputSession::discover);
    }
    QList<QPair<QByteArray, QString>> inputs;
    for (const auto &device : QMediaDevices::audioInputs())
        if (!device.id().isEmpty()) inputs.append({device.id(), device.description()});
    replace(inputs);
}
void InputSession::replace(const QList<QPair<QByteArray, QString>> &devices) {
    if (m_inputs == devices) return;
    stop();
    m_inputs = devices;
    if (index() < 0) m_selected.clear();
    emit changed();
}
QStringList InputSession::choices() const {
    QStringList result{tr("No input selected")};
    for (const auto &item : m_inputs) result.append(item.second);
    return result;
}
int InputSession::index() const {
    if (m_selected.isEmpty()) return 0;
    for (int i = 0; i < m_inputs.size(); ++i)
        if (m_inputs[i].first == m_selected) return i + 1;
    return -1;
}
void InputSession::select(int i) {
    if (i < 0 || i > m_inputs.size()) return;
    stop();
    m_selected = i ? m_inputs.at(i - 1).first : QByteArray{};
    emit changed();
}
void InputSession::setGain(int value) {
    m_gain = qBound(0, value, 100);
    emit changed();
}
void InputSession::reset() {
    stop();
    m_devices.reset();
    m_inputs.clear();
    m_selected.clear();
    m_gain = 100;
    emit changed();
}
void InputSession::stop() {
    ++m_generation;
    m_active = false;
}
quint64 InputSession::begin(const QByteArray &device) {
    stop();
    if (device.isEmpty() || device != m_selected || index() <= 0) return 0;
    m_active = true;
    return m_generation;
}
bool InputSession::process(quint64 stream, QList<qint16> &mono) const {
    if (!m_active || !stream || stream != m_generation || mono.size() > 4800) {
        std::fill(mono.begin(), mono.end(), 0);
        return false;
    }
    for (auto &sample : mono) sample = qint16(int(sample) * m_gain / 100);
    return true;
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
    if (m_playback && (!muted() || !m_speakers || (m_speakers->available() && !m_speakers->silenced())))
        m_playback->audio.setMuted(!muted());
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
        if (m_speakers) m_speakers->attach(&playback->audio);
        connect(&playback->audio, &QAudioOutput::mutedChanged, this, &InlineMedia::changed);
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
