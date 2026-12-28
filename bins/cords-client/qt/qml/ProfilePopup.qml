pragma ComponentBehavior: Bound
import Cords
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import QtQuick.Dialogs

CordsDialog {
    id: popup
    required property Controller desktop
    property string account: ""
    readonly property var profile: desktop.state.profile || ({})
    readonly property bool loaded: profile.account === account
    property bool nameDirty: false
    property bool nameSaving: false
    property var reviewedHeads: []
    function reloadName() {
        if (!loaded)
            return;
        name.text = profile.name || "";
        reviewedHeads = profile.heads || [];
        nameDirty = false;
    }
    property bool manualPlayback: false
    property bool playbackPaused: false
    objectName: "expandedProfile"
    title: "Account profile"
    width: Math.min(440, parent ? parent.width - 32 : 440)
    closePolicy: Popup.NoAutoClose
    function requestClose() {
        if (desktop.busy || avatarEditor.visible)
            return;
        if (nameDirty)
            discard.open();
        else
            close();
    }
    Shortcut {
        sequence: "Escape"
        enabled: popup.visible && !avatarEditor.visible && !discard.visible && !removePicture.visible && !pictureFile.visible
        onActivated: popup.requestClose()
    }
    FileDialog {
        id: pictureFile
        title: "Choose a profile picture"
        nameFilters: ["Pictures (*.jxl *.png *.jpg *.jpeg *.gif *.webp *.apng)"]
        onAccepted: popup.desktop.prepareAvatar(selectedFile)
    }
    AvatarEditor {
        id: avatarEditor
        parent: Overlay.overlay
        draft: popup.desktop.state.avatarDraft || ({})
        operationBusy: popup.desktop.busy
        errorText: popup.desktop.state.error || ""
        onChooseRequested: pictureFile.open()
        onSaveRequested: (id, x, y, zoom, shape) => popup.desktop.saveAvatar(id, x, y, zoom, shape)
        onCancelRequested: if (!popup.desktop.busy)
            popup.desktop.cancelAvatar()
    }
    ConfirmDialog {
        id: discard
        title: "Discard profile name edits?"
        explanation: "Your unsaved name will be lost."
        confirmText: "Discard"
        operation: function () {
            popup.nameDirty = false;
            popup.close();
        }
    }
    ConfirmDialog {
        id: removePicture
        title: "Remove profile picture?"
        explanation: "Publish a signed profile update without a picture. Recipients may retain previously delivered images."
        confirmText: "Remove picture"
        operation: function () {
            popup.desktop.removeAvatar(popup.reviewedHeads);
        }
    }
    onOpened: {
        nameDirty = false;
        nameSaving = false;
        name.clear();
        reloadName();
        manualPlayback = false;
        playbackPaused = false;
        if (account && !desktop.busy)
            desktop.loadProfile(account);
    }
    onClosed: {
        manualPlayback = false;
        playbackPaused = false;
    }
    onAccountChanged: {
        manualPlayback = false;
        playbackPaused = false;
    }
    Connections {
        target: popup.desktop
        function onStateChanged() {
            if (!popup.visible)
                return;
            if (popup.nameSaving && !popup.desktop.busy) {
                popup.nameSaving = false;
                if (!popup.desktop.state.error && popup.desktop.state.notice === "Signed profile saved")
                    popup.reloadName();
            } else if (!popup.nameDirty)
                popup.reloadName();
        }
    }
    Connections {
        target: Theme
        function onReducedMotionChanged() {
            popup.manualPlayback = false;
        }
        function onDisableAnimationsChanged() {
            popup.manualPlayback = false;
        }
    }
    footer: Item {
        implicitHeight: 58
        CordsButton {
            text: "Close"
            anchors.right: parent.right
            anchors.top: parent.top
            anchors.margins: 12
            enabled: !popup.desktop.busy && !avatarEditor.visible
            onClicked: popup.requestClose()
        }
    }
    contentHeight: Math.min(profileContent.implicitHeight, parent ? parent.height - 210 : 520)
    ScrollView {
        id: profileScroll
        anchors.fill: parent
        clip: true
        contentWidth: availableWidth
        ColumnLayout {
            id: profileContent
            width: profileScroll.availableWidth
            spacing: 12
            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: 56
                color: Theme.elevated
                radius: Theme.radius
            }
            CordsAvatar {
                id: profileAvatar
                objectName: "publicProfileAvatar"
                Layout.topMargin: -44
                Layout.leftMargin: 16
                account: popup.account
                name: popup.loaded ? popup.profile.name || popup.account : popup.account
                Layout.preferredWidth: 80
                Layout.preferredHeight: 80
                shape: popup.profile.shape || "circle"
                source: popup.loaded ? popup.profile.image || "" : ""
                playing: popup.opened && !popup.playbackPaused
                motionOverride: popup.manualPlayback
            }
            CordsButton {
                readonly property bool running: !popup.playbackPaused && (popup.manualPlayback || (!Theme.reducedMotion && !Theme.disableAnimations))
                text: running ? "Pause avatar" : "Play avatar"
                visible: popup.loaded && profileAvatar.animated
                enabled: profileAvatar.imageError.length === 0
                onClicked: {
                    popup.playbackPaused = running;
                    popup.manualPlayback = !running;
                }
            }
            CordsLabel {
                text: profileAvatar.imageError
                visible: text.length > 0
                color: Theme.warning
                Layout.fillWidth: true
            }
            CordsLabel {
                text: popup.loaded && popup.profile.name ? popup.profile.name : "Verified account"
                font.pixelSize: Theme.headingSize
                Layout.fillWidth: true
            }
            CordsLabel {
                Layout.fillWidth: true
                visible: !!popup.desktop.state.shareAvailability && popup.account !== popup.desktop.state.account
                text: (popup.desktop.liveActivity.available || []).includes(popup.account) ? "Available on this server" : "Availability unknown"
                color: Theme.secondary
            }
            CordsField {
                text: popup.account
                readOnly: true
                selectByMouse: true
                Layout.fillWidth: true
                Accessible.name: "Account fingerprint"
            }
            CordsButton {
                text: "Copy fingerprint"
                onClicked: popup.desktop.copy(popup.account)
            }
            CordsLabel {
                visible: !popup.loaded
                text: popup.desktop.busy ? "Loading verified profile…" : "Profile unavailable. Try again after reconnecting."
                color: Theme.secondary
                Layout.fillWidth: true
            }
            CordsLabel {
                visible: !!popup.profile.pending
                text: popup.profile.pending || ""
                color: Theme.warning
                Layout.fillWidth: true
            }
            CordsLabel {
                visible: popup.loaded && (popup.profile.conflicts || []).length > 0
                text: "Conflicting signed profile changes need review: " + (popup.profile.conflicts || []).join(", ")
                color: Theme.warning
                Layout.fillWidth: true
            }
            CordsField {
                id: name
                onTextEdited: popup.nameDirty = true
                visible: popup.account === popup.desktop.state.account && popup.loaded
                placeholderText: "New public display name"
                maximumLength: 100
                Layout.fillWidth: true
            }
            CordsButton {
                text: "Sign and save name"
                visible: name.visible
                enabled: !popup.desktop.busy && popup.nameDirty && name.text.trim().length > 0 && (popup.profile.conflicts || []).length === 0
                onClicked: {
                    popup.nameSaving = true;
                    popup.desktop.saveProfileName(name.text, popup.reviewedHeads);
                }
            }
            Flow {
                visible: name.visible
                Layout.fillWidth: true
                spacing: 8
                CordsButton {
                    text: "Change picture…"
                    enabled: !popup.desktop.busy && !popup.nameDirty && (popup.profile.conflicts || []).length === 0
                    onClicked: pictureFile.open()
                }
                CordsButton {
                    text: "Remove picture…"
                    visible: !!popup.profile.image
                    enabled: !popup.desktop.busy && !popup.nameDirty && (popup.profile.conflicts || []).length === 0
                    onClicked: removePicture.open()
                }
            }
            CordsLabel {
                visible: popup.nameDirty
                text: "Save or discard your name edit before changing the picture."
                color: Theme.secondary
                Layout.fillWidth: true
            }
            CordsLabel {
                text: popup.desktop.state.error || ""
                color: Theme.danger
                Layout.fillWidth: true
            }
        }
    }
}
