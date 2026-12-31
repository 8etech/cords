pragma ComponentBehavior: Bound
import Cords
import QtQuick
import QtQuick.Layouts
import QtQuick.Controls.Basic

Rectangle {
    id: card
    required property Controller desktop
    required property string route
    required property string messageId
    required property bool inView
    property string objectId: ""
    property string website: ""
    property string fileName: ""
    property bool videoHint: false
    property bool audioHint: false
    property int byteCount: 0
    readonly property bool large: byteCount > 8388608
    readonly property string kind: audioHint ? "audio" : videoHint ? "video" : "image"
    property bool requested: false
    property bool stopped: false
    readonly property bool wantsPreview: !stopped && (!large || requested)
    readonly property bool external: website.length > 0
    property bool direct: false
    property real maxVisualHeight: 300
    readonly property bool permitted: inView && !!desktop.state.unlocked && (direct
        ? (!external && route === desktop.state.directFocus && !desktop.state.directIncomplete)
        : (desktop.state.previewsAllowed !== false && route === desktop.state.route))
        && (!external || !!desktop.state.preferences?.linkPreviews)
    readonly property string identity: JSON.stringify([desktop.state.account, desktop.state.server, route, messageId, objectId, website, permitted])
    property bool submitted: false
    signal expand()
    objectName: external ? "inlineLink" : "inlineAttachment"
    color: Theme.input
    radius: Theme.radius
    border.width: 1
    border.color: Theme.divider
    clip: true
    implicitWidth: 400
    // Keep only the measured size when releasing offscreen media.
    property real retainedHeight: 0
    implicitHeight: !external && !media.loaded && retainedHeight > 0 ? retainedHeight : panel.implicitHeight + 16
    function timestamp(ms) {
        const seconds = Math.floor(Math.max(ms, 0) / 1000);
        return Math.floor(seconds / 60) + ":" + String(seconds % 60).padStart(2, "0");
    }
    function discard() {
        if (submitted && desktop) desktop.releaseInline(media);
        if (media.loaded && !media.failed && !external) retainedHeight = height;
        submitted = false;
        media.reset();
    }
    onIdentityChanged: {
        requested = false;
        if (media && (submitted || media.loaded)) discard();
    }
    Timer {
        interval: 275
        running: card.permitted && card.wantsPreview && !card.submitted && !media.loaded && !!card.desktop.state.connected
        repeat: true
        onTriggered: {
            if (card.permitted && card.wantsPreview && !media.loaded)
                card.submitted = card.desktop.requestInline(media, card.route, card.messageId, card.objectId, card.website, card.large && card.requested);
        }
    }
    Rectangle {
        visible: card.external
        width: 3
        height: parent.height
        color: Theme.accent
    }
    ColumnLayout {
        id: panel
        x: 10
        y: 8
        width: Math.max(1, parent.width - 20)
        spacing: 6
        CordsLabel {
            Layout.fillWidth: true
            visible: card.external
            text: "Website · unverified  ·  " + card.website.split("/")[2]
            color: Theme.secondary
            elide: Text.ElideRight
            maximumLineCount: 1
            font.pixelSize: Theme.captionSize
        }
        CordsLabel {
            Layout.fillWidth: true
            objectName: "previewCaption"
            visible: card.external || !media.loaded || media.failed
            font.bold: card.external && !!media.title
            maximumLineCount: 3
            elide: Text.ElideRight
            text: media.failed ? (card.external ? (media.failureReason || "Website title unavailable") : "Preview unavailable · use Save")
                : media.title || (!card.desktop.state.connected ? "Offline" : card.external ? "Fetching title…"
                    : !card.wantsPreview ? (card.stopped ? "Preview stopped" : "Load and verify before playing")
                    : !card.submitted ? "Waiting to load " + card.kind
                    : "Verifying " + card.kind + " · " + media.progress + "%")
        }
        CordsButton {
            objectName: "inlineLoad"
            visible: !card.external && (media.loaded || card.submitted || !!card.desktop.state.connected)
                && (!media.loaded || media.failed || card.large)
            readonly property bool stop: card.wantsPreview && !media.failed
            text: stop ? (media.loaded ? "Unload" : "Cancel preview")
                : media.failed ? "Retry preview" : "Load " + card.kind + (card.large ? " · " + (card.byteCount / 1048576).toFixed(1) + " MiB" : "")
            Accessible.name: text + " " + card.fileName
            enabled: stop || (card.permitted && !!card.desktop.state.connected)
            onClicked: {
                const stopping = stop;
                card.discard();
                card.retainedHeight = 0;
                card.stopped = stopping;
                card.requested = !stopping;
            }
        }
        InlineMedia {
            id: media
            objectName: "inlineSurface"
            Layout.fillWidth: true
            Layout.preferredHeight: Math.min(card.maxVisualHeight, Math.max(72, panel.width / ratio))
            visible: !card.external && loaded && !failed && !audioOnly
            Accessible.role: Accessible.Graphic
            Accessible.name: (movie ? "Verified video " : "Verified image ") + card.fileName
            activeFocusOnTab: visible
            Keys.onSpacePressed: media.movie ? media.toggle() : card.expand()
            Keys.onReturnPressed: media.movie ? media.toggle() : card.expand()
            Rectangle {
                anchors.fill: parent
                color: "transparent"
                border.width: media.activeFocus ? 2 : 0
                border.color: Theme.focus
            }
            TapHandler {
                onTapped: media.movie ? media.toggle() : card.expand()
            }
            CordsButton {
                anchors.centerIn: parent
                visible: media.movie && !media.playing
                objectName: "inlinePlay"
                text: "Play video"
                onClicked: media.toggle()
            }
        }
        RowLayout {
            visible: !card.external && media.movie && !media.failed
            CordsButton {
                objectName: "inlinePlayback"
                text: media.playing ? "Pause" : media.audioOnly ? "Play audio" : "Play"
                Accessible.name: text + " " + card.fileName
                onClicked: media.toggle()
            }
            CordsButton {
                text: media.muted ? "Unmute" : "Mute"
                enabled: (media.playing || media.duration > 0) && (!media.muted || (card.desktop.speakers.available && !card.desktop.speakers.silenced))
                help: card.desktop.speakers.silenced ? "Playback is muted in Audio settings"
                    : media.muted && !card.desktop.speakers.available ? "Choose an available playback device in Audio settings" : ""
                Accessible.name: text + " " + card.fileName
                onClicked: media.toggleMute()
            }
            CordsSlider {
                id: timeline
                Layout.fillWidth: true
                Layout.minimumWidth: 0
                enabled: media.seekable
                from: 0
                to: Math.max(1, media.duration)
                value: media.position
                live: false
                onMoved: if (!pressed) media.seek(value)
                onPressedChanged: if (!pressed && enabled) media.seek(position * to)
                Accessible.name: (media.audioOnly ? "Audio position " : "Video position ") + card.fileName
            }
            CordsLabel {
                visible: panel.width > 310
                font.pixelSize: Theme.captionSize
                color: Theme.secondary
                text: media.duration > 0 ? card.timestamp(timeline.position * timeline.to) + " / " + card.timestamp(media.duration) : "Ready"
            }
        }
    }
}
