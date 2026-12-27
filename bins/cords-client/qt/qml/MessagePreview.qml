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
    readonly property bool external: website.length > 0
    readonly property bool permitted: inView && !!desktop.state.unlocked && route === desktop.state.route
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
    onIdentityChanged: if (media && (submitted || media.loaded)) discard()
    Timer {
        interval: 275
        running: card.permitted && !card.submitted && !media.loaded && !!card.desktop.state.connected
        repeat: true
        onTriggered: {
            if (card.permitted && !media.loaded)
                card.submitted = card.desktop.requestInline(media, card.route, card.messageId, card.objectId, card.website);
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
            text: media.failed ? (card.external ? "Website title unavailable" : "Preview unavailable · use Save")
                : media.title || (!card.desktop.state.connected ? "Offline" : card.external ? "Fetching title…"
                    : card.videoHint ? "Verifying video…" : "Verifying image…")
        }
        InlineMedia {
            id: media
            objectName: "inlineSurface"
            Layout.fillWidth: true
            Layout.preferredHeight: Math.min(300, Math.max(72, panel.width / ratio))
            visible: !card.external && loaded && !failed
            Accessible.role: Accessible.Graphic
            Accessible.name: (movie ? "Verified video " : "Verified image ") + card.fileName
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
                text: media.playing ? "Pause" : "Play"
                onClicked: media.toggle()
            }
            CordsButton {
                text: media.muted ? "Unmute" : "Mute"
                enabled: media.playing
                onClicked: media.toggleMute()
            }
            Slider {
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
                Accessible.name: "Video position"
                palette.highlight: Theme.accent
                palette.button: Theme.secondary
                palette.mid: Theme.controlBorder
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
